use std::collections::{BTreeSet, HashSet};

use laravel::context;
use laravel::lang;
use laravel::model::{create, update};
use laravel::validation::invalid;

use crate::actions::delete_entity;
use crate::actions::publish_record::{explain_failure, refused};
use crate::graph::{Graph, ZoneIssue};
use crate::models::{
    Change, ChangeAction, DeadEnds, DnsRecord, Domain, EntityType, LinkedAccount, ZoneCheck, ZoneEdit, ZoneRecords,
};
use crate::sources::{self, Access, ObservedDomain, ObservedRecord, ZoneRecord, normalize_target};

/// What a person wants to have settled in the DNS of a domain.
pub struct ZoneWish {
    /// Where its email belongs, when its records say several things.
    pub mailbox: Option<String>,
    pub fixes: Vec<ZoneIssue>,
    /// The keys of records to remove, whatever else happens.
    pub remove: Vec<String>,
}

/// The account where the DNS of a domain can be changed.
struct Host<'a> {
    domain: &'a Domain,
    account: LinkedAccount,
    access: Access,
}

/// Changes the DNS of a domain at its provider, which takes effect right away, and says what was done.
/// Nothing happens when it isn't what the person was shown anymore.
pub async fn edit_zone(domain: &Domain, wish: &ZoneWish) -> laravel::Result<String> {
    let graph = Graph::load().await?;
    let Some(review) = graph.review_zone(domain, wish.mailbox.as_deref(), &graph.paths()) else {
        invalid!(publish => outdated(domain));
    };

    let mut keys: HashSet<&str> = wish.remove.iter().map(String::as_str).collect();
    let mut add: Vec<ZoneRecord> = Vec::new();

    for &code in &wish.fixes {
        let Some(finding) = review.findings.iter().find(|finding| finding.code == code) else {
            invalid!(publish => outdated(domain));
        };
        keys.extend(finding.remove.iter().map(String::as_str));
        add.extend(finding.add.iter().cloned());
    }

    let remove: Vec<ZoneRecord> = review
        .records
        .iter()
        .filter(|reviewed| reviewed.is_editable && keys.contains(reviewed.key.as_str()))
        .map(|reviewed| reviewed.record.clone())
        .collect();

    if remove.len() != keys.len() {
        invalid!(publish => outdated(domain));
    }

    let mut done = Vec::new();
    let mut edit = None;

    if !remove.is_empty() || !add.is_empty() {
        let host = Host::of(domain).await?;
        let live = host.read().await?;
        let is_touched = |record: &&ZoneRecord| {
            let is_beside =
                |other: &ZoneRecord| (&other.name, &other.record_type) == (&record.name, &record.record_type);
            remove.iter().chain(&add).any(is_beside)
        };
        let shown: Vec<_> = review
            .records
            .iter()
            .map(|reviewed| reviewed.record)
            .filter(is_touched)
            .collect();
        let now: Vec<_> = live.iter().filter(is_touched).collect();
        let is_shown = |record: &&ZoneRecord| shown.iter().any(|other| other.is_same(record));

        if shown.len() != now.len() || !now.iter().all(is_shown) {
            host.remember(live).await?;
            invalid!(publish => outdated(domain));
        }

        let (change, made) = host.edit(live, remove, add).await?;
        done.push(change.summary);
        edit = Some(made);
    }

    if wish.fixes.contains(&ZoneIssue::HostingKeepsMail)
        && let Some(account) = graph.hosting_that_keeps_mail(&domain.name)
    {
        done.push(route_mail(domain, account.id, false, edit).await?.summary);
    }

    if done.is_empty() {
        invalid!(publish => lang::get!("Nothing was chosen."));
    }

    Ok(done.join(" "))
}

/// Puts back what an edit removed, and removes what it added, as far as that wasn't done since.
pub async fn undo_zone_edit(mut edit: ZoneEdit) -> laravel::Result<String> {
    let domain = Domain::find_or_fail(edit.domain_id).await?;

    if edit.undone_at.is_some() {
        invalid!(publish => lang::get!("This was already undone."));
    }

    let mut done = Vec::new();
    let mut undo = None;

    if !edit.removed.0.is_empty() || !edit.added.0.is_empty() {
        let host = Host::of(&domain).await?;
        let live = host.read().await?;
        let is_there = |record: &&ZoneRecord| live.iter().any(|other| other.is_same(record));
        let remove: Vec<_> = edit.added.0.iter().filter(is_there).cloned().collect();
        let add: Vec<_> = edit
            .removed
            .0
            .iter()
            .filter(|record| !is_there(record))
            .cloned()
            .collect();

        if remove.is_empty() && add.is_empty() {
            host.remember(live).await?;
            done.push(summary(&domain, 0, 0));
        } else {
            let (change, made) = host.edit(live, remove, add).await?;
            done.push(change.summary);
            undo = Some(made);
        }
    }

    if let Some(id) = edit.mail_account_id {
        done.push(route_mail(&domain, id, !edit.is_mail_local, undo).await?.summary);
    }

    update!(edit {
        undone_at: laravel::now().timestamp()
    })
    .await?;

    Ok(done.join(" "))
}

impl<'a> Host<'a> {
    async fn of(domain: &'a Domain) -> laravel::Result<Self> {
        let Some(account) = LinkedAccount::dns_hosts().await?.remove(&domain.name) else {
            invalid!(publish => lang::get!(
                "Link the account that hosts the DNS of :domain under Sync first.",
                domain = domain.name
            ));
        };
        let Ok(access) = account.access() else {
            invalid!(publish => refused(&account.name));
        };

        Ok(Self {
            domain,
            account,
            access,
        })
    }

    async fn read(&self) -> laravel::Result<Vec<ZoneRecord>> {
        match sources::read_zone(&self.access, &self.domain.name).await {
            Ok(records) => Ok(records),
            Err(error) => {
                tracing::warn!(account = self.account.name, %error, "the DNS of a domain couldn't be read");
                invalid!(publish => explain_failure(&error, &self.account.name));
            }
        }
    }

    async fn edit(
        mut self,
        live: Vec<ZoneRecord>,
        remove: Vec<ZoneRecord>,
        add: Vec<ZoneRecord>,
    ) -> laravel::Result<(Change, ZoneEdit)> {
        let zone = &self.domain.name;
        let result = sources::edit_zone(&self.access, zone, &remove, &add).await;
        let is_in = |records: &[ZoneRecord], record: &ZoneRecord| records.iter().any(|other| other.is_same(record));

        let after = match &result {
            Ok(()) => {
                let kept = live.iter().filter(|record| !is_in(&remove, record));
                kept.chain(&add).cloned().collect()
            }
            // Some of it can have come through...
            Err(_) => sources::read_zone(&self.access, zone)
                .await
                .unwrap_or_else(|_| live.clone()),
        };
        let removed: Vec<_> = remove.into_iter().filter(|record| !is_in(&after, record)).collect();
        let added: Vec<_> = add.into_iter().filter(|record| is_in(&after, record)).collect();

        let done = if removed.is_empty() && added.is_empty() {
            None
        } else {
            let edit = create!(ZoneEdit {
                domain_id: self.domain.id,
                removed: ZoneRecords(removed.clone()),
                added: ZoneRecords(added.clone()),
                changed_by: author(),
                changed_at: laravel::now().timestamp(),
            })
            .await?;
            let summary = summary(self.domain, removed.len(), added.len());
            let change = Change::record(self.domain, ChangeAction::Update, summary).await?;
            self.update_observation(&removed, &added, &after).await?;
            forget(&self.domain.name, &removed).await?;

            Some((change, edit))
        };
        self.remember(after).await?;
        Box::pin(crate::actions::apply_safe_differences()).await?;

        match (result, done) {
            (Err(error), _) => {
                tracing::warn!(account = self.account.name, %error, "the DNS of a domain couldn't be changed");
                invalid!(publish => explain_failure(&error, &self.account.name));
            }
            (Ok(()), Some(done)) => Ok(done),
            (Ok(()), None) => invalid!(publish => lang::get!("Nothing was chosen.")),
        }
    }

    async fn remember(&self, records: Vec<ZoneRecord>) -> laravel::Result<()> {
        let check = ZoneCheck::query()
            .filter(ZoneCheck::domain_id.eq(self.domain.id))
            .first()
            .await?;
        let now = laravel::now().timestamp();

        match check {
            Some(mut check) => {
                update!(check {
                    linked_account_id: self.account.id,
                    records: ZoneRecords(records),
                    checked_at: now,
                })
                .await
            }
            None => create!(ZoneCheck {
                domain_id: self.domain.id,
                linked_account_id: self.account.id,
                records: ZoneRecords(records),
                dead_ends: DeadEnds::default(),
                checked_at: now,
            })
            .await
            .map(drop),
        }
    }

    /// Updates what the provider reported last, so that the edit isn't seen as a new difference. `after` is
    /// everything that the zone has now.
    async fn update_observation(
        &mut self,
        removed: &[ZoneRecord],
        added: &[ZoneRecord],
        after: &[ZoneRecord],
    ) -> laravel::Result<()> {
        let mut observation = self.account.observation.clone();
        let zone = &self.domain.name;
        let others: BTreeSet<String> = observation
            .domains
            .iter()
            .map(|domain| domain.name.clone())
            .filter(|name| name != zone)
            .collect();
        let own: Vec<_> = sources::made_by_host(self.account.source, zone, after, &others)
            .into_iter()
            .filter_map(ZoneRecord::for_visitors)
            .collect();
        let domain = observation.domains.iter_mut().find(|domain| domain.name == *zone);

        if let Some(ObservedDomain {
            records: Some(records),
            delegated,
            ..
        }) = domain
        {
            let removed: Vec<_> = removed.iter().filter_map(ZoneRecord::for_visitors).collect();
            let is_kept = |record: &ObservedRecord| {
                let is_removed = removed.iter().any(|gone| {
                    (&gone.hostname, &gone.record_type, &gone.target)
                        == (&record.hostname, &record.record_type, &record.target)
                });

                !is_removed && !own.contains(record)
            };
            records.retain(is_kept);
            records.extend(
                added
                    .iter()
                    .filter_map(ZoneRecord::for_visitors)
                    .filter(|record| !own.contains(record)),
            );
            *delegated = sources::delegated_in(zone, after);
            observation.made_by_host.retain(is_kept);
            observation.made_by_host.extend(own);
        }

        let account = &mut self.account;
        update!(account { observation }).await
    }
}

/// Removes records from the inventory that aren't in DNS anymore, and names that nothing else knows. A name
/// below a part that the zone handed on stays, because the inventory has it for the zone that was handed it.
async fn forget(zone: &str, removed: &[ZoneRecord]) -> laravel::Result<()> {
    for record in removed.iter().filter_map(ZoneRecord::for_visitors) {
        let graph = Graph::load().await?;
        let Some(subdomain) = graph
            .subdomain_named(&record.hostname)
            .filter(|_| graph.dns_zone_of(&record.hostname) == Some(zone))
        else {
            continue;
        };
        let (gone, others): (Vec<&DnsRecord>, Vec<&DnsRecord>) = graph
            .dns_records
            .iter()
            .filter(|other| other.subdomain_id == subdomain.id)
            .partition(|other| {
                other.record_type == record.record_type && normalize_target(&other.target) == record.target
            });

        for gone in &gone {
            delete_entity(*gone, true).await?;
        }

        let is_known = graph
            .edges_to(subdomain.into())
            .any(|edge| edge.from.entity_type != EntityType::DnsRecord);

        if !gone.is_empty() && others.is_empty() && !is_known {
            delete_entity(subdomain, true).await?;
        }
    }

    Ok(())
}

/// Tells a hosting whether the email of a domain is its own, as part of an edit of the DNS or as one by
/// itself.
async fn route_mail(
    domain: &Domain,
    account_id: u64,
    is_local: bool,
    edit: Option<ZoneEdit>,
) -> laravel::Result<Change> {
    let mut account = LinkedAccount::find_or_fail(account_id).await?;
    let Ok(access) = account.access() else {
        invalid!(publish => refused(&account.name));
    };

    if let Err(error) = sources::route_mail(&access, &domain.name, is_local).await {
        tracing::warn!(account = account.name, %error, "the email routing of a domain couldn't be changed");
        invalid!(publish => explain_failure(&error, &account.name));
    }

    match edit {
        Some(mut edit) => {
            update!(edit {
                mail_account_id: account.id,
                is_mail_local: is_local,
            })
            .await?;
        }
        None => {
            create!(ZoneEdit {
                domain_id: domain.id,
                mail_account_id: account.id,
                is_mail_local: is_local,
                changed_by: author(),
                changed_at: laravel::now().timestamp(),
            })
            .await?;
        }
    }

    let mut observation = account.observation.clone();
    for routing in &mut observation.mail_routings {
        if routing.domain == domain.name {
            routing.is_local = is_local;
        }
    }
    let summary = if is_local {
        lang::get!(
            ":source now keeps the email of :domain itself.",
            source = account.name,
            domain = domain.name
        )
    } else {
        lang::get!(
            ":source now hands the email of :domain to its mail servers.",
            source = account.name,
            domain = domain.name
        )
    };
    update!(account { observation }).await?;

    Change::record(domain, ChangeAction::Update, summary).await
}

fn author() -> String {
    context::get_hidden::<String>("author").unwrap_or_default()
}

fn outdated(domain: &Domain) -> String {
    lang::get!(
        "The DNS of :domain is different by now. Look at it again before you change it.",
        domain = domain.name
    )
}

fn summary(domain: &Domain, removed: usize, added: usize) -> String {
    lang::get!(
        "The DNS of :domain was changed: :removed removed, :added added.",
        domain = domain.name,
        removed = removed.to_string(),
        added = added.to_string()
    )
}
