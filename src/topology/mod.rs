//! A read-only map of the way requests take from the internet to the apps and their data. None of
//! it is stored: every node and line is worked out from the inventory.

mod build;
mod icons;
mod mermaid;
mod view;

use std::collections::BTreeSet;

use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::models::EntityType;

pub use build::build_topology;
pub use mermaid::to_mermaid;
pub use view::{Focus, Selection, View, collapse_model, focus_ids, focus_visible, path_through, view};

pub(crate) const INTERNET: &str = "internet";
pub(crate) const DNS_GROUP: &str = "group-dns";
pub(crate) const LAN_GROUP: &str = "group-lan";
pub(crate) const CLOUD_GROUP: &str = "group-cloud";

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct TopologyModel {
    pub items: Vec<TopologyItem>,
    pub edges: Vec<TopologyEdge>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopologyItem {
    pub id: String,
    pub parent_id: Option<String>,
    pub group: bool,
    pub layer: TopologyLayer,
    pub kind: TopologyKind,
    pub title: String,
    pub subtitle: String,
    pub icon: &'static str,
    /// Whether the subtitle is an address or a port.
    pub mono: bool,
    /// How many items a group holds.
    pub count: Option<usize>,
    pub problem: bool,
    pub project: String,
    pub entity_type: Option<EntityType>,
    pub entity_id: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TopologyEdge {
    pub id: String,
    pub source: String,
    pub target: String,
    pub label: String,
    pub kind: TopologyEdgeKind,
    pub problem: bool,
}

/// The layers a request passes, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum TopologyLayer {
    Internet,
    Dns,
    Ip,
    Nat,
    Proxy,
    Compute,
    App,
    Data,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum TopologyKind {
    Internet,
    Dns,
    Ip,
    Isp,
    Nat,
    Proxy,
    Certificate,
    Lan,
    Hypervisor,
    Vm,
    Host,
    Container,
    App,
    Database,
    Cache,
    Storage,
    External,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum TopologyEdgeKind {
    Request,
    Dependency,
}

impl TopologyEdge {
    pub fn is_request(&self) -> bool {
        self.kind == TopologyEdgeKind::Request
    }
}

impl TopologyModel {
    pub fn item(&self, id: &str) -> Option<&TopologyItem> {
        self.items.iter().find(|item| item.id == id)
    }

    /// The groups an item is in, from the nearest one outwards.
    pub fn ancestors<'a>(&'a self, id: &str) -> impl Iterator<Item = &'a TopologyItem> {
        let parent = |item: &TopologyItem| self.item(item.parent_id.as_deref()?);

        std::iter::successors(self.item(id).and_then(parent), move |item| parent(item))
    }

    /// The given items that exist, together with the groups they are in.
    fn with_ancestors(&self, ids: impl IntoIterator<Item = String>) -> BTreeSet<String> {
        ids.into_iter()
            .filter(|id| self.item(id).is_some())
            .flat_map(|id| {
                let ancestors: Vec<_> = self.ancestors(&id).map(|item| item.id.clone()).collect();

                ancestors.into_iter().chain([id])
            })
            .collect()
    }

    /// Adds a line, or marks the same line that is already there as a problem too.
    fn connect(&mut self, source: &str, target: &str, label: &str, kind: TopologyEdgeKind, problem: bool) {
        let name = match kind {
            TopologyEdgeKind::Request => "request",
            TopologyEdgeKind::Dependency => "dependency",
        };
        let id = format!("{source}->{target}:{name}:{label}");

        if let Some(edge) = self.edges.iter_mut().find(|edge| edge.id == id) {
            edge.problem |= problem;
            return;
        }

        self.edges.push(TopologyEdge {
            id,
            source: source.to_owned(),
            target: target.to_owned(),
            label: label.to_owned(),
            kind,
            problem,
        });
    }
}
