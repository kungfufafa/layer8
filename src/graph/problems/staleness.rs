use std::collections::{BTreeMap, BTreeSet, HashMap};

use laravel::time::Timestamp;
use laravel::time::civil::Date;

use super::{Findings, ProblemCode, Severity};
use crate::graph::{DifferenceOrigin, Graph};
use crate::models::{ComputeNode, EntityKey, MonitorStatus, Relation};

/// The latest time that something other than a person vouched for an entity.
struct Vouch {
    at: Timestamp,
    /// The account or server that read it, or `None` for a monitor that found it up.
    source: Option<String>,
}

impl Findings<'_> {
    /// What nobody made sure of for too long: entities, and the links that people made, which are
    /// counted at the entity that they start at. An entity's age counts from the latest check or
    /// read of it, else from its last change, and a link's from its check, else from the last change
    /// of where it starts. Neither counts from before checks existed.
    pub(super) fn check_staleness(&mut self) {
        let graph = self.graph;
        let Some(last_changes) = &graph.last_changes else {
            return;
        };
        if !graph.can_be_stale() {
            return;
        }
        let confirmations = graph.confirmations();

        for entity in graph.keys() {
            let checked = graph.checks.get(&entity).map(|check| check.at);
            let confirmation = confirmations
                .get(&entity)
                .filter(|confirmation| Some(confirmation.at) > checked);
            let latest = confirmation.map(|confirmation| confirmation.at).or(checked);
            let since = graph.counted_from(latest.or_else(|| last_changes.get(&entity).copied()).and_then(date));
            let age = -graph.days_left(since);

            if age <= graph.verification_max_days {
                continue;
            }

            let finding = self
                .add(Severity::Info, ProblemCode::DataStale, entity)
                .with("since", since.to_string())
                .with("days", age)
                .with("is_checked", confirmation.is_none() && checked.is_some());
            match confirmation.map(|confirmation| &confirmation.source) {
                Some(Some(source)) => finding.with("source", source.as_str()),
                Some(None) => finding.with("is_monitored", true),
                None => finding,
            };
        }

        let mut stale_links: BTreeMap<EntityKey, usize> = BTreeMap::new();

        for relation in graph.relations.iter().filter(|relation| relation.source.is_empty()) {
            let start = relation.from_key();
            let since = graph.counted_from(
                relation
                    .last_verified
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
    /// The entities whose age counts from their last change, which only the stale check needs: those
    /// that nothing and nobody vouched for, and where links that nobody checked start.
    pub(crate) fn aged_by_changes(&self) -> Vec<EntityKey> {
        if !self.can_be_stale() {
            return Vec::new();
        }

        let confirmations = self.confirmations();
        let unvouched = self
            .keys()
            .filter(|entity| !self.checks.contains_key(entity) && !confirmations.contains_key(entity));
        let link_starts = self
            .relations
            .iter()
            .filter(|relation| relation.source.is_empty() && relation.last_verified.is_none())
            .map(Relation::from_key);

        unvouched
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

    /// When an account or a server last read each entity, whether or not it matched, or a monitor
    /// last found it up. A source that stopped reading vouches only up to its last read.
    fn confirmations(&self) -> HashMap<EntityKey, Vouch> {
        let comparison = self.compare();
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

        confirmations
    }
}

fn date(time: Timestamp) -> Option<Date> {
    Some(time.in_tz("UTC").ok()?.date())
}
