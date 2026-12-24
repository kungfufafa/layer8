use std::collections::HashMap;

use crate::topology::{TopologyEdge, TopologyEdgeKind, TopologyItem, TopologyModel};

/// A map that is still being drawn, which knows where to find what is already on it.
#[derive(Default)]
pub(super) struct Draft {
    pub model: TopologyModel,
    items: HashMap<String, usize>,
    edges: HashMap<String, usize>,
}

impl Draft {
    pub fn item(&self, id: &str) -> Option<&TopologyItem> {
        self.items.get(id).map(|&index| &self.model.items[index])
    }

    pub fn add(&mut self, item: TopologyItem) {
        if !self.items.contains_key(&item.id) {
            self.items.insert(item.id.clone(), self.model.items.len());
            self.model.items.push(item);
        }
    }

    /// Adds a line, or marks the same line that is already there as a problem too.
    pub fn connect(&mut self, source: &str, target: &str, label: &str, kind: TopologyEdgeKind, problem: bool) {
        let name = match kind {
            TopologyEdgeKind::Request => "request",
            TopologyEdgeKind::Dependency => "dependency",
        };
        let id = format!("{source}->{target}:{name}:{label}");

        if let Some(&index) = self.edges.get(&id) {
            self.model.edges[index].problem |= problem;
            return;
        }

        self.edges.insert(id.clone(), self.model.edges.len());
        self.model.edges.push(TopologyEdge {
            id,
            source: source.to_owned(),
            target: target.to_owned(),
            label: label.to_owned(),
            kind,
            problem,
        });
    }
}
