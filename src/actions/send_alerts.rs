use std::collections::{BTreeMap, BTreeSet};

use laravel::model::{row, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::{cache, db, lang};
use serde_json::{Map, Value};

use crate::actions::{Subject, announce, drop_what_is_over, hand_out_due, send_overdue, ups_by_channel};
use crate::graph::{AdminProblem, Graph, Interruption, Part, ProblemCode, Target, Windows, admin_problems};
use crate::models::{
    Alert, AlertItem, AlertKind, Announcement, DataStore, EntityKey, EntityType, Monitor, MonitorStatus,
    NotificationChannel, Outage, Process, Subscription, SyncFailure, format_time,
};

/// Tells every channel what went down, came back, is about to expire, or is otherwise wrong until
/// someone solves it. Each channel gets each alert once, and one that fails is tried again on its own.
pub async fn send_alerts() -> laravel::Result<()> {
    decide_alerts().await?;

    send_overdue().await
}

/// Decides what to tell and hands it to the queue, without waiting for any channel.
pub async fn decide_alerts() -> laravel::Result<()> {
    // The scheduler and the processes that watch it can do this at the same moment...
    cache::lock("send-alerts", 5.minutes())?.get(decide).await?;

    Ok(())
}

/// A paused channel is told too, and hears what is still true of it once it's resumed. What a maintenance window
/// covers isn't decided on while it's open, so that once it ended, what is still true is told as new, and what was
/// solved meanwhile never is.
async fn decide() -> laravel::Result<()> {
    let channels = NotificationChannel::query()
        .order_by(NotificationChannel::id)
        .get()
        .await?;

    if channels.is_empty() {
        return Ok(());
    }

    let graph = Graph::load().await?;
    let now = laravel::now().timestamp();
    let windows = Windows::open_at(now).await?;
    let mut targets = graph.targets();
    targets.retain(|target| !target.monitor.is_paused);
    let is_muted = |monitor_id: u64| {
        targets
            .iter()
            .find(|target| target.monitor.id == monitor_id)
            .is_some_and(|target| graph.is_muted(&windows, &[graph.watched_by(target.monitor)], now))
    };

    let mut fallen = Outage::query()
        .filter(Outage::ended_at.is_null())
        .filter(Outage::is_announced.eq(false))
        .order_by(Outage::id)
        .get()
        .await?;
    fallen.retain(|outage| !is_muted(outage.monitor_id));

    for group in group(&targets, fallen) {
        announce(
            &channels,
            &graph,
            group.alert(AlertKind::Down, &targets),
            &group.about(Subject::Down),
            async || {
                update!(Outage::query().filter(Outage::id.is_in(group.ids())) { is_announced: true }).await?;
                Ok(())
            },
        )
        .await?;
    }

    let mut recovered = Outage::query()
        .filter(Outage::ended_at.is_not_null())
        .filter(Outage::is_end_announced.eq(false))
        .order_by(Outage::id)
        .get()
        .await?;
    recovered.retain(|outage| !is_muted(outage.monitor_id));

    for (channel, ids) in ups_by_channel(&channels, &recovered).await? {
        let mine: Vec<Outage> = recovered
            .iter()
            .filter(|outage| ids.contains(&outage.id))
            .cloned()
            .collect();
        for group in group(&targets, mine) {
            announce(
                std::slice::from_ref(&channel),
                &graph,
                group.alert(AlertKind::Up, &targets),
                &group.about(Subject::Up),
                async || Ok(()),
            )
            .await?;
        }
    }
    if !recovered.is_empty() {
        let ids: Vec<u64> = recovered.iter().map(|outage| outage.id).collect();
        update!(Outage::query().filter(Outage::id.is_in(ids)) { is_end_announced: true }).await?;
    }

    let audible: Vec<Target> = targets
        .iter()
        .filter(|target| !is_muted(target.monitor.id))
        .cloned()
        .collect();
    warn_about_certificates(&channels, &graph, &audible).await?;
    warn_about_problems(&channels, &graph, &windows).await?;

    hand_out_due().await
}

/// Outages that belong together, because they're on the same server.
struct Group<'a> {
    members: Vec<(&'a Target<'a>, Outage)>,
}

fn group<'a>(targets: &'a [Target<'a>], outages: Vec<Outage>) -> Vec<Group<'a>> {
    let mut groups: BTreeMap<(Option<&str>, u64), Group> = BTreeMap::new();

    for outage in outages {
        let Some(target) = targets.iter().find(|target| target.monitor.id == outage.monitor_id) else {
            continue;
        };
        let key = match target.place.as_deref() {
            Some(place) => (Some(place), 0),
            None => (None, target.monitor.id),
        };
        let group = groups.entry(key).or_insert_with(|| Group { members: Vec::new() });
        group.members.push((target, outage));
    }

    groups.into_values().collect()
}

impl Group<'_> {
    fn ids(&self) -> Vec<u64> {
        self.members.iter().map(|(_, outage)| outage.id).collect()
    }

    /// That each outage began or ended, and on which monitor.
    fn about(&self, news: fn(u64) -> Subject) -> Vec<Subject> {
        self.members
            .iter()
            .flat_map(|(_, outage)| [news(outage.id), Subject::Monitor(outage.monitor_id)])
            .collect()
    }

    fn alert(&self, kind: AlertKind, targets: &[Target<'_>]) -> Alert {
        let place = self.members[0].0.place.clone();
        let mut names: Vec<String> = Vec::new();
        let mut items: Vec<AlertItem> = Vec::new();
        let mut reasons: Vec<&str> = Vec::new();

        for (target, outage) in &self.members {
            if !names.contains(&target.name) {
                names.push(target.name.clone());
                items.push(AlertItem::new(subject_of(target), &target.name, ""));
            }

            if !reasons.contains(&outage.reason.as_str()) {
                reasons.push(&outage.reason);
            }
        }

        let mut neighbors = targets
            .iter()
            .filter(|target| target.place == place && target.monitor.status != MonitorStatus::Pending);
        let is_everything = neighbors.all(|neighbor| {
            self.members
                .iter()
                .any(|(target, _)| target.monitor.id == neighbor.monitor.id)
        });
        let count = names.len();
        let name = match &place {
            Some(place) if count > 1 && is_everything => {
                lang::get!(":place, with everything on it (:count)", place = place, count = count)
            }
            Some(place) if count > 1 => lang::get!(":count services on :place", count = count, place = place),
            _ => names[0].clone(),
        };

        Alert {
            kind,
            name,
            reason: reasons.join(" "),
            items,
            place,
            since: self.members.iter().map(|(_, outage)| outage.started_at).min(),
            until: self.members.iter().filter_map(|(_, outage)| outage.ended_at).max(),
            link: "/monitors".to_owned(),
        }
    }
}

/// The item that a monitor watches, or the monitor itself when it only has an address.
fn subject_of(target: &Target<'_>) -> String {
    target
        .entity
        .map_or_else(|| format!("monitor:{}", target.monitor.id), |entity| entity.to_string())
}

async fn warn_about_certificates(
    channels: &[NotificationChannel],
    graph: &Graph,
    targets: &[Target<'_>],
) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let mut expiring: Vec<(&Target, Timestamp)> = targets
        .iter()
        .filter_map(|target| Some((target, target.monitor.expiring_certificate(now)?)))
        .filter(|(target, expiry)| target.monitor.certificate_announced != Some(*expiry))
        .collect();
    expiring.sort_by_key(|(_, expiry)| *expiry);

    let Some((first, _)) = expiring.first() else {
        return Ok(());
    };
    // Every channel has its own time zone, but a certificate's date only differs by hours...
    let describe = |expiry: &Timestamp| -> laravel::Result<String> {
        let days = expiry.duration_since(now).as_secs() / 86400;
        let time = format_time(&expiry.in_tz(&channels[0].timezone)?);

        Ok(if days < 0 || *expiry <= now {
            lang::get!("Expired on :time.", time = time)
        } else {
            lang::get!("Expires on :time, :days days from now.", time = time, days = days)
        })
    };
    let is_alone = expiring.len() == 1;
    let alert = Alert {
        kind: AlertKind::Certificate,
        name: if is_alone {
            first.name.clone()
        } else {
            lang::get!(":count addresses", count = expiring.len())
        },
        reason: if is_alone {
            describe(&expiring[0].1)?
        } else {
            String::new()
        },
        items: expiring
            .iter()
            .map(|(target, expiry)| Ok(AlertItem::new(subject_of(target), &target.name, describe(expiry)?)))
            .collect::<laravel::Result<_>>()?,
        place: first.place.clone().filter(|_| is_alone),
        since: None,
        until: None,
        link: "/monitors".to_owned(),
    };

    let about: Vec<Subject> = expiring
        .iter()
        .map(|(target, expiry)| Subject::Certificate {
            monitor_id: target.monitor.id,
            expires_at: expiry.as_second(),
        })
        .collect();

    announce(channels, graph, alert, &about, async || {
        for (target, expiry) in expiring {
            update!(Monitor::query().filter(Monitor::id.eq(target.monitor.id)) {
                certificate_announced: expiry
            })
            .await?;
        }

        Ok(())
    })
    .await
}

/// Tells once about every problem that lasts, and again only after it was over and came back. What a window covers
/// waits until it ended.
async fn warn_about_problems(
    channels: &[NotificationChannel],
    graph: &Graph,
    windows: &Windows,
) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    // Every channel has its own time zone, but these times only have to show about how old something is...
    let conditions = conditions(graph, &admin_problems(graph).await?, &channels[0].timezone)?;
    let told = Announcement::query().get().await?;
    let is_told = |condition: &Condition| told.iter().any(|row| condition.is(&row.subject, &row.stage));
    // Right after a break nothing is late yet, which doesn't mean that it was solved...
    let can_tell = |stage: &str| match stage {
        "stopped" => Process::has_witness(&graph.heartbeats),
        "unread" | "backup_overdue" => graph.is_caught_up(),
        _ => true,
    };
    let over: Vec<u64> = told
        .iter()
        .filter(|row| can_tell(&row.stage))
        .filter(|row| {
            !conditions
                .iter()
                .any(|condition| condition.is(&row.subject, &row.stage))
        })
        .map(|row| row.id)
        .collect();

    if !over.is_empty() {
        db::transaction(async move |_| {
            Announcement::query()
                .filter(Announcement::id.is_in(over))
                .delete()
                .await?;
            drop_what_is_over().await
        })
        .await?;
    }

    for kind in [
        ConditionKind::Process,
        ConditionKind::Expiry,
        ConditionKind::Backup,
        ConditionKind::Overdue,
        ConditionKind::Storage,
        ConditionKind::Tunnel,
        ConditionKind::Token,
        ConditionKind::Unread,
        ConditionKind::Other,
    ] {
        let new: Vec<&Condition> = conditions
            .iter()
            .filter(|condition| condition.kind == kind && !is_told(condition))
            .filter(|condition| !graph.is_muted(windows, &[graph.item_of(&condition.item)], now))
            .collect();

        if new.is_empty() {
            continue;
        }

        let about: Vec<Subject> = new
            .iter()
            .map(|condition| Subject::Problem {
                subject: condition.subject.clone(),
                stage: condition.stage.clone(),
            })
            .collect();

        announce(channels, graph, kind.alert(&new), &about, async || {
            let rows = new.iter().map(|condition| {
                row!(Announcement {
                    subject: &condition.subject,
                    stage: &condition.stage,
                })
            });
            Announcement::insert(rows).await?;

            Ok(())
        })
        .await?;
    }

    Ok(())
}

/// Something wrong that lasts, in the same words for a message of its own and in a list.
struct Condition {
    kind: ConditionKind,
    code: Option<ProblemCode>,
    /// What it is remembered as told by, which changes when it starts over.
    subject: String,
    /// What it is about, such as `subscription:5`.
    item: String,
    stage: String,
    name: String,
    detail: String,
}

pub(crate) async fn alerted_listed(graph: &Graph) -> laravel::Result<BTreeSet<(String, Option<ProblemCode>)>> {
    let now = laravel::now().timestamp();
    let mut alerted = BTreeSet::new();
    for target in graph.targets() {
        if target.monitor.is_paused {
            continue;
        }
        let Some(entity) = target.entity else {
            continue;
        };
        if target.monitor.status == MonitorStatus::Down {
            alerted.insert((entity.to_string(), Some(ProblemCode::NotAnswering)));
        }
        if target.monitor.expiring_certificate(now).is_some() {
            alerted.insert((entity.to_string(), Some(ProblemCode::CertificateExpiring)));
        }
    }
    for condition in conditions(graph, &admin_problems(graph).await?, "UTC")? {
        if let Some(code) = condition.code {
            alerted.insert((condition.item, Some(code)));
        }
    }

    Ok(alerted)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ConditionKind {
    Process,
    Expiry,
    Backup,
    Overdue,
    Storage,
    Tunnel,
    Token,
    Unread,
    /// A problem apart from the inventory that has no words of its own here yet.
    Other,
}

impl Condition {
    fn of(part: Part) -> Self {
        match part {
            Part::Process { process } => {
                let command = process.command();
                let (name, detail) = match process {
                    Process::Scheduler => (
                        lang::get!("Layer8's scheduler isn't running"),
                        lang::get!(
                            "Until :command runs again, nothing is read or checked, and no backup starts.",
                            command = command
                        ),
                    ),
                    Process::Worker => (
                        lang::get!("Layer8's worker isn't running"),
                        lang::get!(
                            "Until :command runs again, backups and evaluations wait.",
                            command = command
                        ),
                    ),
                    Process::Web => (
                        lang::get!("Layer8's web pages aren't running"),
                        lang::get!("Until :command runs again, nobody can open Layer8.", command = command),
                    ),
                    Process::Copier => (
                        lang::get!("Layer8's worker for copies isn't running"),
                        lang::get!(
                            "Until :command runs again, copies between storages wait.",
                            command = command
                        ),
                    ),
                };

                Self {
                    kind: ConditionKind::Process,
                    code: None,
                    subject: format!("process:{command}"),
                    item: format!("process:{command}"),
                    stage: "stopped".to_owned(),
                    name,
                    detail,
                }
            }
            Part::Account {
                id,
                name,
                source,
                failure,
            } => Self {
                kind: if failure == Some(SyncFailure::Unauthorized) {
                    ConditionKind::Token
                } else {
                    ConditionKind::Unread
                },
                code: None,
                subject: format!("linked_account:{id}"),
                item: format!("linked_account:{id}"),
                stage: stage_of(failure).to_owned(),
                name: name.to_owned(),
                detail: explain_account(failure, source.name()),
            },
            Part::Server { id, name, failure } => Self {
                kind: ConditionKind::Unread,
                code: None,
                subject: format!("server_connection:{id}"),
                item: format!("server_connection:{id}"),
                stage: stage_of(failure).to_owned(),
                name: name.to_owned(),
                detail: match failure {
                    Some(failure) => failure.explain_server(name),
                    None => lang::get!(":name isn't read anymore.", name = name),
                },
            },
        }
    }

    fn is(&self, subject: &str, stage: &str) -> bool {
        self.subject == subject && self.stage == stage
    }
}

/// What the problem list shows of the problems that people are told about, and what keeps Layer8 from
/// staying up to date.
fn conditions(graph: &Graph, apart: &[AdminProblem], timezone: &str) -> laravel::Result<Vec<Condition>> {
    let mut conditions: Vec<Condition> = Vec::new();
    let describe = |time: Timestamp| -> laravel::Result<String> { Ok(format_time(&time.in_tz(timezone)?)) };

    for problem in graph.problems(&graph.paths()) {
        let subject = problem.entity.to_string();
        let reason = problem.values.get("reason").and_then(Value::as_str).unwrap_or_default();
        let (kind, subject, stage, detail) = match problem.code {
            ProblemCode::SubscriptionExpiry
            | ProblemCode::SubscriptionExpiryCritical
            | ProblemCode::SubscriptionExpiryPast => {
                let Some(subscription) = graph.find::<Subscription>(problem.entity.id) else {
                    continue;
                };
                let Some(date) = subscription.expires_on else {
                    continue;
                };
                let stage = match problem.code {
                    ProblemCode::SubscriptionExpiryPast => "past",
                    ProblemCode::SubscriptionExpiryCritical => "critical",
                    _ => "warning",
                };

                let time = date.strftime("%d/%m/%Y").to_string();
                let detail = if stage == "past" {
                    lang::get!("Its subscription expired on :time.", time = time)
                } else {
                    lang::get!(
                        "Its subscription expires on :time, :days days from now.",
                        time = time,
                        days = graph.days_left(date)
                    )
                };

                // A renewed subscription starts over...
                (ConditionKind::Expiry, format!("{subject}:{date}"), stage, detail)
            }
            ProblemCode::BackupFailed | ProblemCode::BackupOverdue => {
                let (kind, stage, detail) = describe_backup(problem.code, &problem.values.to_map(), describe)?;

                (kind, subject, stage, detail)
            }
            ProblemCode::BackupCopyFailed => (ConditionKind::Backup, subject, "copy_failed", copy_failed(reason)),
            ProblemCode::RestoreFailed => (
                ConditionKind::Backup,
                subject,
                "restore_failed",
                lang::get!("A backup couldn't be restored: :reason", reason = reason),
            ),
            ProblemCode::TunnelDown => {
                let (stage, detail) = match problem.values.get("status").and_then(Value::as_str) {
                    Some("degraded") => (
                        "degraded",
                        lang::get!("The tunnel lost some of its connections. It still works."),
                    ),
                    Some("inactive") => ("down", lang::get!("The tunnel was never connected.")),
                    _ => ("down", lang::get!("The tunnel is disconnected.")),
                };

                (ConditionKind::Tunnel, subject, stage, detail)
            }
            _ => continue,
        };

        // Two backup plans of one database are one problem of that database...
        if !conditions.iter().any(|known| known.is(&subject, stage)) {
            conditions.push(Condition {
                kind,
                code: Some(problem.code),
                subject,
                item: problem.entity.to_string(),
                stage: stage.to_owned(),
                name: backed_up(graph, problem.entity, problem.label),
                detail,
            });
        }
    }

    for problem in apart {
        let (kind, stage, detail) = describe_apart(problem, describe)?;

        conditions.push(Condition {
            kind,
            code: Some(problem.code),
            subject: problem.subject.clone(),
            item: problem.subject.clone(),
            stage,
            name: problem.label.clone(),
            detail,
        });
    }

    for Interruption { part, since } in graph.interruptions() {
        let mut condition = Condition::of(part);

        if let Some(since) = since {
            let time = describe(since)?;
            let last = match part {
                Part::Process { .. } => lang::get!("It last ran on :time.", time = time),
                Part::Account { .. } | Part::Server { .. } => lang::get!("It was last read on :time.", time = time),
            };
            condition.detail = format!("{} {last}", condition.detail);
        }

        conditions.push(condition);
    }

    Ok(conditions)
}

/// What is wrong apart from the inventory: Layer8's own backup, a storage, or a problem that has no words of its
/// own here yet, which is still told under its code.
fn describe_apart(
    problem: &AdminProblem,
    describe: impl Fn(Timestamp) -> laravel::Result<String>,
) -> laravel::Result<(ConditionKind, String, String)> {
    let values = &problem.values;

    match problem.code {
        ProblemCode::StorageUnreachable => {
            let since: Timestamp = serde_json::from_value(values["since"].clone())?;
            let reason = values["reason"].as_str().unwrap_or_default();
            let detail = lang::get!(
                "It can't be reached since :time: :reason",
                time = describe(since)?,
                reason = reason
            );

            Ok((ConditionKind::Storage, "storage_unreachable".to_owned(), detail))
        }
        ProblemCode::StorageNearlyFull => {
            let percent = values["used_percent"].as_u64().unwrap_or_default();

            Ok((
                ConditionKind::Storage,
                "storage_nearly_full".to_owned(),
                lang::get!(":percent% of its space is used.", percent = percent),
            ))
        }
        ProblemCode::BackupFailed | ProblemCode::BackupOverdue => {
            let (kind, stage, detail) = describe_backup(problem.code, values, describe)?;

            Ok((kind, stage.to_owned(), detail))
        }
        ProblemCode::BackupCopyFailed => Ok((
            ConditionKind::Backup,
            "copy_failed".to_owned(),
            copy_failed(values["reason"].as_str().unwrap_or_default()),
        )),
        code => {
            let stage = serde_json::to_value(code)?.as_str().unwrap_or("problem").to_owned();
            let detail = match values.get("reason").and_then(Value::as_str) {
                Some(reason) => reason.to_owned(),
                None => lang::get!("The Problems page says what to do about it."),
            };

            Ok((ConditionKind::Other, stage, detail))
        }
    }
}

/// Folders and a Docker volume are named with what they are, which the name of a database already says.
fn backed_up(graph: &Graph, entity: EntityKey, label: String) -> String {
    let holds_files = || {
        graph
            .backup_plans
            .iter()
            .any(|plan| plan.data_store_id == entity.id && plan.place().is_none())
    };

    match graph.find::<DataStore>(entity.id) {
        Some(store) if entity.entity_type == EntityType::DataStore && holds_files() => {
            format!("{} {label}", graph.name_of_kind("data_store", &store.kind))
        }
        _ => label,
    }
}

/// The second copy of a backup that failed every try, of a client's database or of Layer8's own.
fn copy_failed(reason: &str) -> String {
    lang::get!("The second copy of the latest backup failed: :reason", reason = reason)
}

/// A backup that failed or is overdue, of a client's database or of Layer8's own.
fn describe_backup(
    code: ProblemCode,
    values: &Map<String, Value>,
    describe: impl Fn(Timestamp) -> laravel::Result<String>,
) -> laravel::Result<(ConditionKind, &'static str, String)> {
    if code == ProblemCode::BackupFailed {
        let reason = values.get("reason").and_then(Value::as_str).unwrap_or_default();

        return Ok((
            ConditionKind::Backup,
            "backup_failed",
            lang::get!("The latest backup failed: :reason", reason = reason),
        ));
    }

    let since: Option<Timestamp> = serde_json::from_value(values["since"].clone())?;
    let time = since.map(describe).transpose()?.unwrap_or_default();
    let detail = if values["is_running"] == true {
        lang::get!(
            "Its backup is running since :time and still isn't finished.",
            time = time
        )
    } else {
        lang::get!("Its backup is overdue. The latest one is from :time.", time = time)
    };

    Ok((ConditionKind::Overdue, "backup_overdue", detail))
}

/// A failure that needs someone is told apart from one that can be over the next time.
fn stage_of(failure: Option<SyncFailure>) -> &'static str {
    match failure {
        Some(SyncFailure::Unauthorized) => "refused",
        Some(SyncFailure::Untrusted) => "untrusted",
        Some(SyncFailure::Unreachable | SyncFailure::Unexpected) | None => "unread",
    }
}

fn explain_account(failure: Option<SyncFailure>, source: &str) -> String {
    match failure {
        Some(SyncFailure::Unauthorized) => lang::get!(":source refuses its token.", source = source),
        Some(SyncFailure::Unreachable) => lang::get!(":name couldn't be reached.", name = source),
        Some(SyncFailure::Untrusted) => lang::get!(":source has another certificate than before.", source = source),
        Some(SyncFailure::Unexpected) => lang::get!(":source gave an answer that couldn't be read.", source = source),
        None => lang::get!(":name isn't read anymore.", name = source),
    }
}

impl ConditionKind {
    /// One message about everything of this kind that is new, with a list when that's more than one.
    fn alert(self, conditions: &[&Condition]) -> Alert {
        let count = conditions.len();
        let (link, name) = match self {
            Self::Process => (
                "/problems",
                lang::get!(":count parts of Layer8 aren't running", count = count),
            ),
            Self::Expiry => (
                "/renewals",
                lang::get!(":count subscriptions expire soon", count = count),
            ),
            Self::Backup => ("/backups", lang::get!(":count backups failed", count = count)),
            Self::Overdue => ("/backups", lang::get!(":count backups are overdue", count = count)),
            Self::Storage => (
                "/backup-destinations",
                lang::get!(":count storages need attention", count = count),
            ),
            Self::Tunnel => ("/hops", lang::get!(":count tunnels lost connections", count = count)),
            Self::Token => (
                "/syncs",
                lang::get!(":count accounts refuse their tokens", count = count),
            ),
            Self::Unread => (
                "/syncs",
                lang::get!(":count accounts and servers can't be read", count = count),
            ),
            Self::Other => ("/problems", lang::get!(":count problems need attention", count = count)),
        };
        let (name, reason) = match conditions {
            [condition] => (condition.name.clone(), condition.detail.clone()),
            _ => (name, String::new()),
        };
        // One storage is fixed on its own page, which Masalah opens too...
        let link = match conditions {
            [condition] => condition
                .item
                .strip_prefix("backup_destination:")
                .map_or_else(|| link.to_owned(), |id| format!("/backup-destinations/{id}")),
            _ => link.to_owned(),
        };

        Alert {
            kind: AlertKind::Problem,
            name,
            reason,
            items: conditions
                .iter()
                .map(|condition| AlertItem::new(&condition.item, &condition.name, &condition.detail))
                .collect(),
            place: None,
            since: None,
            until: None,
            link,
        }
    }
}

#[cfg(test)]
mod tests {
    use laravel::Application;
    use serde_json::{Map, json};

    use super::*;
    use crate::graph::Severity;

    fn problem(values: Map<String, Value>) -> AdminProblem {
        AdminProblem {
            code: ProblemCode::DataStale,
            severity: Severity::Error,
            subject: "layer8:self_backup".to_owned(),
            label: "Layer8".to_owned(),
            values,
        }
    }

    #[laravel::test(app = crate::testing::create)]
    async fn a_code_without_words_of_its_own_is_told_under_its_name(_app: Application) -> laravel::Result<()> {
        let no_time = |_| -> laravel::Result<String> { Err(laravel::Error::msg("no time is described")) };

        let (kind, stage, detail) = describe_apart(&problem(Map::new()), no_time)?;
        assert_eq!(
            (kind, stage.as_str(), detail.as_str()),
            (
                ConditionKind::Other,
                "data_stale",
                "Cara menanganinya ada di halaman Masalah."
            )
        );

        let reason = json!({ "reason": "The copy at the provider is a week old." });
        let (_, _, detail) = describe_apart(&problem(reason.as_object().cloned().unwrap_or_default()), no_time)?;
        assert_eq!(detail, "The copy at the provider is a week old.");

        Ok(())
    }
}
