use std::collections::{BTreeMap, BTreeSet, HashMap};

use laravel::time::Timestamp;
use laravel::time::civil::Date;

use super::{Findings, ProblemCode, Severity};
use crate::graph::{DifferenceOrigin, Graph};
use crate::models::{ComputeNode, Deployment, EntityKey, EntityType, MonitorStatus, Relation};

/// The latest time that something other than a person vouched for an entity.
struct Vouch {
    at: Timestamp,
    /// The account or server that read it, or `None` for a monitor that found it up.
    source: Option<String>,
}

impl Findings<'_> {
    /// What nobody made sure of for too long: entities, and links, which are counted at the entity
    /// that they start at. What an account or a server read counts from its last read. What people
    /// keep counts from when they last checked or changed it, and their links from their check, else
    /// from the last change of where they start. Nothing counts from before checks existed. A part
    /// counts only what it holds, from what the whole inventory read.
    pub(super) fn check_staleness(&mut self) {
        let graph = self.graph;
        let Some(last_changes) = &graph.last_changes else {
            return;
        };
        if !graph.can_be_stale() {
            return;
        }
        let confirmations = graph.whole().confirmations();
        let read_at = graph.whole().read_at();

        for entity in graph.keys() {
            let checked = graph.checks.get(&entity).map(|check| check.at);
            let changed = last_changes.get(&entity).copied();
            let confirmation = confirmations
                .get(&entity)
                .filter(|confirmation| Some(confirmation.at) > checked);
            let latest = confirmation.map_or(checked.max(changed), |confirmation| Some(confirmation.at));
            let since = graph.counted_from(latest.and_then(date));
            let age = -graph.days_left(since);

            if age <= graph.verification_max_days {
                continue;
            }

            let is_checked = confirmation.is_none() && checked.is_some() && checked >= changed;
            let finding = self
                .add(Severity::Info, ProblemCode::DataStale, entity)
                .with("since", since.to_string())
                .with("days", age)
                .with("is_checked", is_checked)
                .with(
                    "is_changed",
                    confirmation.is_none() && !is_checked && changed.and_then(date) == Some(since),
                );
            match confirmation.map(|confirmation| &confirmation.source) {
                Some(Some(source)) if !graph.hides_name(source) => finding.with("source", source.as_str()),
                Some(Some(_)) => finding,
                Some(None) => finding.with("is_monitored", true),
                None => finding,
            };
        }

        let mut stale_links: BTreeMap<EntityKey, usize> = BTreeMap::new();

        for relation in &graph.relations {
            let start = relation.from_key();
            let read = read_at.get(relation.source.as_str()).copied().and_then(date);
            let since = graph.counted_from(
                relation
                    .last_verified
                    .max(read)
                    .or_else(|| last_changes.get(&start).copied().and_then(date)),
            );

            if -graph.days_left(since) > graph.verification_max_days {
                *stale_links.entry(start).or_default() += 1;
            }
        }

        for (entity, count) in stale_links {
            self.add(Severity::Info, ProblemCode::LinksStale, entity)
                .with("count", count)
                .with("max_days", graph.verification_max_days);
        }
    }
}

impl Graph {
    /// The entities whose age may count from their last change, which only the stale check needs:
    /// those that people keep, and where links start that nobody checked and no source reads.
    pub(crate) fn aged_by_changes(&self) -> Vec<EntityKey> {
        if !self.can_be_stale() {
            return Vec::new();
        }

        let confirmations = self.confirmations();
        let read_at = self.read_at();
        let kept_by_people = self.keys().filter(|entity| {
            let checked = self.checks.get(entity).map(|check| check.at);
            confirmations
                .get(entity)
                .is_none_or(|confirmation| Some(confirmation.at) <= checked)
        });
        let link_starts = self
            .relations
            .iter()
            .filter(|relation| relation.last_verified.is_none() && !read_at.contains_key(relation.source.as_str()))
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

    /// When each account and connected server last read, by the name that the history and links use.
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
        let mut confirm = |entity: EntityKey, at: Timestamp, source: Option<String>| {
            if confirmations.get(&entity).is_none_or(|latest| at > latest.at) {
                confirmations.insert(entity, Vouch { at, source });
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
            let at = match difference.origin {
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
            };

            if let (Some(entity), Some(at)) = (difference.entity, at) {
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
        let environments: Vec<(EntityKey, Timestamp, Option<String>)> = confirmations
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
                    vouch.at,
                    vouch.source.clone(),
                ))
            })
            .collect();
        for (environment, at, source) in environments {
            if confirmations.get(&environment).is_none_or(|latest| at > latest.at) {
                confirmations.insert(environment, Vouch { at, source });
            }
        }

        confirmations
    }
}

fn date(time: Timestamp) -> Option<Date> {
    Some(time.in_tz("UTC").ok()?.date())
}
