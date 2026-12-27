use std::collections::{BTreeMap, BTreeSet, HashMap};

use laravel::time::Timestamp;
use laravel::time::civil::Date;

use super::{Findings, ProblemCode, Severity};
use crate::graph::{DifferenceOrigin, Graph, Said};
use crate::models::{ComputeNode, Deployment, EntityKey, EntityType, MonitorStatus, Relation};

/// The latest time that something other than a person vouched for an entity.
struct Vouch {
    at: Timestamp,
    /// The account or server that read it, or `None` for a monitor that found it up.
    source: Option<Said>,
    /// What was read: the entity itself, or the app or server that an environment was read along with.
    read: EntityKey,
}

impl Findings<'_> {
    /// What nobody made sure of for too long: entities, and links, which are counted at the entity
    /// that they start at. What an account or a server read counts from its last read. What people
    /// keep counts from when they last checked, changed, or made it, and their links from their check
    /// or when they were made, else from the last change of where they start. Nothing counts from
    /// before checks existed. A part counts only what it holds, from what the whole inventory read.
    pub(super) fn check_staleness(&mut self) {
        let graph = self.graph;
        let Some(last_changes) = &graph.last_changes else {
            return;
        };
        if !graph.can_be_stale() {
            return;
        }
        let confirmations = graph.whole().confirmations();

        for entity in graph.keys() {
            let checked = graph.checks.get(&entity).map(|check| check.at);
            let changed = last_changes.get(&entity).copied();
            let made_or_changed = changed.max(graph.made_at(entity));
            let confirmation = confirmations
                .get(&entity)
                .filter(|confirmation| Some(confirmation.at) > checked);
            let latest = confirmation.map_or(checked.max(made_or_changed), |confirmation| Some(confirmation.at));
            let since = graph.counted_from(latest.and_then(date));
            let age = -graph.days_left(since);

            if age <= graph.verification_max_days {
                continue;
            }

            let is_checked = confirmation.is_none() && checked.is_some() && checked >= made_or_changed;
            let finding = self
                .add(Severity::Info, ProblemCode::DataStale, entity)
                .own("since", since.to_string())
                .own("days", age)
                .own("is_checked", is_checked)
                .own(
                    "is_changed",
                    confirmation.is_none() && !is_checked && changed.and_then(date) == Some(since),
                );
            // Someone with limits hears of a source only when it read something that they see, and only when
            // they may read its name: the confirmations are those of the whole inventory...
            match confirmation.filter(|confirmation| graph.row(confirmation.read).is_some()) {
                Some(Vouch {
                    source: Some(source), ..
                }) => match graph.told_said(source) {
                    Some(source) => finding.with("source", source),
                    None => finding,
                },
                Some(Vouch { source: None, .. }) => finding.own("is_monitored", true),
                None => finding,
            };
        }

        let mut stale_links: BTreeMap<EntityKey, usize> = BTreeMap::new();

        for relation in &graph.relations {
            let start = relation.from_key();
            let read = graph.whole().link_read(relation, &confirmations).and_then(date);
            let made = relation.created_at.and_then(date);
            let since = graph.counted_from(
                relation
                    .last_verified
                    .max(read)
                    .max(made)
                    .or_else(|| last_changes.get(&start).copied().and_then(date)),
            );

            if -graph.days_left(since) > graph.verification_max_days {
                *stale_links.entry(start).or_default() += 1;
            }
        }

        for (entity, count) in stale_links {
            self.add(Severity::Info, ProblemCode::LinksStale, entity)
                .own("count", count)
                .with("max_days", Said::fixed(graph.verification_max_days));
        }
    }
}

impl Graph {
    /// The entities whose age may count from their last change, which only the stale check needs:
    /// those that people keep, and where links start that tell neither when they were checked nor made.
    pub(crate) fn aged_by_changes(&self) -> Vec<EntityKey> {
        if !self.can_be_stale() {
            return Vec::new();
        }

        let confirmations = self.confirmations();
        let kept_by_people = self.keys().filter(|entity| {
            let checked = self.checks.get(entity).map(|check| check.at);
            confirmations
                .get(entity)
                .is_none_or(|confirmation| Some(confirmation.at) <= checked)
        });
        let link_starts = self
            .relations
            .iter()
            .filter(|relation| relation.last_verified.is_none() && relation.created_at.is_none())
            .map(Relation::from_key);

        kept_by_people
            .chain(link_starts)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// Whether checks exist for longer than anything may go unchecked.
    fn can_be_stale(&self) -> bool {
        -self.days_left(self.verification_started_on) > self.verification_max_days
    }

    fn counted_from(&self, day: Option<Date>) -> Date {
        day.map_or(self.verification_started_on, |day| {
            day.max(self.verification_started_on)
        })
    }

    /// When the sync that made a link last read. One whose account or server is gone leaves the link to
    /// whichever reads where it starts now, as it leaves what it added to the panel that comes after.
    fn link_read(&self, relation: &Relation, confirmations: &HashMap<EntityKey, Vouch>) -> Option<Timestamp> {
        if relation.source.is_empty() {
            return None;
        }

        let maker = relation
            .account_id
            .map(DifferenceOrigin::Account)
            .or(relation.connection_id.map(DifferenceOrigin::Server));

        maker.and_then(|origin| self.last_read(origin)).or_else(|| {
            confirmations
                .get(&relation.from_key())
                .filter(|vouch| vouch.source.is_some())
                .map(|vouch| vouch.at)
        })
    }

    /// When an account or a server connection that is still there last read.
    fn last_read(&self, origin: DifferenceOrigin) -> Option<Timestamp> {
        match origin {
            DifferenceOrigin::Account(id) => self
                .accounts
                .iter()
                .find(|account| account.id == id)
                .and_then(|account| account.synced_at),
            DifferenceOrigin::Server(id) => self
                .connections
                .iter()
                .find(|connection| connection.id == id)
                .and_then(|connection| connection.read_at),
        }
    }

    /// When each account and connected server last read, by the name that a comparison uses.
    fn read_at(&self) -> HashMap<&str, Timestamp> {
        let mut read_at: HashMap<&str, Timestamp> = HashMap::new();

        for account in &self.accounts {
            if let Some(at) = account.synced_at {
                read_at.insert(&account.name, at);
            }
        }

        for connection in &self.connections {
            if let (Some(at), Some(server)) = (connection.read_at, self.find::<ComputeNode>(connection.compute_node_id))
            {
                read_at.insert(&server.name, at);
            }
        }

        read_at
    }

    /// When an account or a server last read each entity, whether or not it matched, or a monitor
    /// last found it up. A source that stopped reading vouches only up to its last read.
    fn confirmations(&self) -> HashMap<EntityKey, Vouch> {
        let comparison = self.compare();
        let read_at = self.read_at();
        let mut confirmations: HashMap<EntityKey, Vouch> = HashMap::new();
        let mut confirm = |entity: EntityKey, at: Timestamp, source: Option<Said>| {
            if confirmations.get(&entity).is_none_or(|latest| at > latest.at) {
                confirmations.insert(
                    entity,
                    Vouch {
                        at,
                        source,
                        read: entity,
                    },
                );
            }
        };

        for (entity, confirmation) in comparison.confirmed {
            confirm(entity, confirmation.at, Some(confirmation.source));
        }

        for ((entity, _), report) in comparison.reports {
            if let Some(&at) = read_at.get(report.source.as_str()) {
                confirm(entity, at, Some(report.source));
            }
        }

        for difference in comparison.differences {
            if let (Some(entity), Some(at)) = (difference.entity, self.last_read(difference.origin)) {
                confirm(entity, at, Some(difference.source));
            }
        }

        for monitor in &self.monitors {
            let Some((entity, at)) = monitor.entity().zip(monitor.checked_at) else {
                continue;
            };
            let is_up = !monitor.is_paused && monitor.status == MonitorStatus::Up;

            if is_up
                && self
                    .monitor_of(entity)
                    .is_some_and(|watching| watching.id == monitor.id)
            {
                confirm(entity, at, None);
            }
        }

        // The environment that a source puts an app or a server in is read along with it...
        let environments: Vec<(EntityKey, Vouch)> = confirmations
            .iter()
            .filter_map(|(entity, vouch)| {
                let environment_id = match entity.entity_type {
                    EntityType::Deployment => self.find::<Deployment>(entity.id).map(|app| app.environment_id),
                    EntityType::ComputeNode => self
                        .find::<ComputeNode>(entity.id)
                        .and_then(|server| server.environment_id),
                    _ => None,
                }?;
                Some((
                    EntityType::Environment.key(environment_id),
                    Vouch {
                        at: vouch.at,
                        source: vouch.source.clone(),
                        read: *entity,
                    },
                ))
            })
            .collect();
        for (environment, vouch) in environments {
            if confirmations
                .get(&environment)
                .is_none_or(|latest| vouch.at > latest.at)
            {
                confirmations.insert(environment, vouch);
            }
        }

        confirmations
    }
}

fn date(time: Timestamp) -> Option<Date> {
    Some(time.in_tz("UTC").ok()?.date())
}
