use std::collections::HashSet;

use laravel::time::Timestamp;
use laravel::time::civil::Date;

use super::{Findings, ProblemCode, Severity};
use crate::graph::Graph;
use crate::models::{EntityKey, MonitorStatus};

impl Findings<'_> {
    /// What people entered by hand and nobody made sure of for too long. Its age counts from the
    /// last check, or else the last change, but never from before checks existed. What a sync or a
    /// monitor confirms stays fresh by itself.
    pub(super) fn check_staleness(&mut self) {
        let graph = self.graph;
        let comparison = graph.compare();
        let vouched: HashSet<EntityKey> = comparison
            .confirmed
            .into_keys()
            .chain(comparison.reports.into_keys().map(|(entity, _)| entity))
            .chain(
                comparison
                    .differences
                    .into_iter()
                    .filter_map(|difference| difference.entity),
            )
            .collect();

        for entity in graph.keys() {
            if vouched.contains(&entity) || is_watched(graph, entity) {
                continue;
            }

            let checked = graph.checks.get(&entity).map(|check| check.at);
            let since = checked
                .or_else(|| graph.last_changes.get(&entity).copied())
                .and_then(date)
                .map_or(graph.verification_started_on, |date| {
                    date.max(graph.verification_started_on)
                });
            let age = -graph.days_left(since);

            if age > graph.verification_max_days {
                self.add(Severity::Info, ProblemCode::DataStale, entity)
                    .with("since", since.to_string())
                    .with("days", age)
                    .with("is_checked", checked.is_some());
            }
        }
    }
}

fn is_watched(graph: &Graph, entity: EntityKey) -> bool {
    graph
        .monitor_of(entity)
        .is_some_and(|monitor| !monitor.is_paused && monitor.status == MonitorStatus::Up)
}

fn date(time: Timestamp) -> Option<Date> {
    Some(time.in_tz("UTC").ok()?.date())
}
