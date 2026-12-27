use std::collections::{HashMap, HashSet, VecDeque};

use super::{Findings, ProblemCode, Severity};
use crate::graph::Said;
use crate::models::{EntityType, RelationType};

impl Findings<'_> {
    /// Servers that run on themselves through others, which only a mistake or an older version let in.
    pub(super) fn check_hosts(&mut self) {
        let hosts: Vec<(u64, u64)> = self
            .graph
            .relations
            .iter()
            .filter(|relation| {
                relation.rel_type == RelationType::RunsOn
                    && relation.from_type == EntityType::ComputeNode
                    && relation.to_type == EntityType::ComputeNode
            })
            .map(|relation| (relation.from_id, relation.to_id))
            .collect();
        let mut looped = HashSet::new();

        for &(server, host) in &hosts {
            if looped.contains(&server) {
                continue;
            }

            let Some(way) = way_up(&hosts, host, server) else {
                continue;
            };
            let servers: Vec<_> = [server]
                .iter()
                .chain(&way)
                .map(|&id| EntityType::ComputeNode.key(id))
                .collect();
            let names: Vec<_> = servers.iter().map(|&key| self.graph.label(key)).collect();
            let others = servers[1..].to_vec();
            looped.extend(way);

            self.add(
                Severity::Error,
                ProblemCode::RunsOnLoop,
                EntityType::ComputeNode.key(server),
            )
            .with("loop", Said::items(servers, names.join(" → ")))
            .naming(others);
        }
    }
}

/// The servers from `start` up through what they run on to `goal`, both included, when `goal` is up there.
pub fn way_up(hosts: &[(u64, u64)], start: u64, goal: u64) -> Option<Vec<u64>> {
    let mut came_from = HashMap::new();
    let mut waiting = VecDeque::from([start]);

    while let Some(server) = waiting.pop_front() {
        if server == goal {
            let mut way = vec![goal];

            while let Some(&previous) = came_from.get(way.last()?) {
                way.push(previous);
            }
            way.reverse();

            return Some(way);
        }

        for &(guest, host) in hosts {
            if guest == server && host != start && !came_from.contains_key(&host) {
                came_from.insert(host, server);
                waiting.push_back(host);
            }
        }
    }

    None
}
