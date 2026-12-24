use std::collections::BTreeSet;

use serde::Serialize;

use crate::graph::{Graph, Path, Problem, StepKind};
use crate::models::{EntityKey, Workload};
use crate::topology::build::{deploy_id, deploy_id_on, dns_id, entities_of, hop_id, host_id, ip_id, paths_in};
use crate::topology::{DNS_GROUP, INTERNET, TopologyLayer, TopologyModel, build_topology};

/// What someone is looking at on the map.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub scope: Option<EntityKey>,
    pub open: BTreeSet<String>,
    pub hidden: BTreeSet<TopologyLayer>,
    pub focus: Option<Focus>,
    /// Whether to open the groups on the way to the focus, and no others.
    pub reveal: bool,
}

#[derive(Clone, Debug)]
pub enum Focus {
    Subdomain(u64),
    Node(String),
}

/// The part of the map that is visible.
#[derive(Clone, Debug, Serialize)]
pub struct View {
    #[serde(flatten)]
    pub model: TopologyModel,
    pub open: BTreeSet<String>,
    /// The items in focus, unless there is no focus.
    pub focus: Option<BTreeSet<String>>,
    pub subdomains: Vec<Hostname>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Hostname {
    pub id: u64,
    pub host: String,
}

pub fn view(graph: &Graph, paths: &[Path], problems: &[Problem], selection: &Selection) -> View {
    let model = build_topology(graph, paths, problems, selection.scope);
    let paths = paths_in(graph, paths, selection.scope);
    let focus = selection.focus.as_ref().and_then(|focus| match focus {
        Focus::Subdomain(id) => paths
            .iter()
            .find(|path| path.subdomain_id == *id)
            .map(|path| focus_ids(&model, graph, path)),
        Focus::Node(id) => model.item(id).map(|item| path_through(&model, &item.id)),
    });
    let open = match &focus {
        Some(focus) if selection.reveal => groups_on_the_way(&model, focus),
        _ => selection.open.clone(),
    };

    let mut visible = collapse_model(&model, &open, &selection.hidden);

    if let Some(focus) = &focus {
        visible = focus_visible(&visible, focus);
    }

    let mut subdomains: Vec<_> = paths
        .into_iter()
        .map(|path| Hostname {
            id: path.subdomain_id,
            host: path.host.clone(),
        })
        .collect();
    subdomains.sort_by(|a, b| a.host.cmp(&b.host));

    View {
        model: visible,
        open,
        focus,
        subdomains,
    }
}

/// Everything a request for a hostname passes, from the internet to the app and the servers it runs on.
pub fn focus_ids(model: &TopologyModel, graph: &Graph, path: &Path) -> BTreeSet<String> {
    let deployment = path
        .workload_id
        .and_then(|id| graph.find::<Workload>(id))
        .map(|workload| workload.deployment_id);
    let app = deployment.map(|deployment| {
        path.servers
            .first()
            .map(|&server| deploy_id_on(deployment, server))
            .filter(|id| model.item(id).is_some())
            .unwrap_or_else(|| deploy_id(deployment))
    });
    let server_at_address = path
        .address
        .as_deref()
        .filter(|_| path.servers.is_empty())
        .and_then(|address| graph.server_at(address))
        .map(|server| server.id);

    let ids = [INTERNET, DNS_GROUP]
        .into_iter()
        .map(str::to_owned)
        .chain(entities_of(path, StepKind::Dns).map(dns_id))
        .chain(entities_of(path, StepKind::Ip).map(ip_id))
        .chain(entities_of(path, StepKind::Hop).map(hop_id))
        .chain(app)
        .chain(path.servers.iter().copied().chain(server_at_address).map(host_id));

    model.with_ancestors(ids)
}

/// Everything that requests pass before and after they reach a node.
pub fn path_through(model: &TopologyModel, id: &str) -> BTreeSet<String> {
    let before = reachable(model, id, |source, target| (target, source));
    let after = reachable(model, id, |source, target| (source, target));

    model.with_ancestors(before.into_iter().chain(after).map(str::to_owned))
}

fn reachable<'a>(
    model: &'a TopologyModel,
    id: &'a str,
    direct: impl Fn(&'a str, &'a str) -> (&'a str, &'a str),
) -> BTreeSet<&'a str> {
    let mut reached = BTreeSet::from([id]);
    let mut waiting = vec![id];

    while let Some(current) = waiting.pop() {
        for edge in model.edges.iter().filter(|edge| edge.is_request()) {
            let (from, to) = direct(&edge.source, &edge.target);

            if from == current && reached.insert(to) {
                waiting.push(to);
            }
        }
    }

    reached
}

/// Hides the layers that are turned off and what is inside closed groups. Lines to something hidden
/// go to the nearest group around it that is still visible.
pub fn collapse_model(
    model: &TopologyModel,
    open: &BTreeSet<String>,
    hidden: &BTreeSet<TopologyLayer>,
) -> TopologyModel {
    let stand_in = |id: &str| -> Option<&str> {
        let item = model.item(id)?;
        let mut around: Vec<_> = model.ancestors(id).collect();
        around.reverse();
        around.push(item);
        around.retain(|item| !hidden.contains(&item.layer));

        let closed = around
            .iter()
            .position(|around| around.group && !open.contains(&around.id));

        closed
            .map_or_else(|| around.last(), |index| around.get(index))
            .map(|item| item.id.as_str())
    };
    let mut visible = TopologyModel::default();

    for item in model.items.iter().filter(|item| stand_in(&item.id) == Some(&item.id)) {
        let mut item = item.clone();
        item.parent_id = item.parent_id.as_deref().and_then(stand_in).map(str::to_owned);
        visible.items.push(item);
    }

    for edge in &model.edges {
        if let (Some(source), Some(target)) = (stand_in(&edge.source), stand_in(&edge.target))
            && source != target
            && model.ancestors(source).all(|group| group.id != target)
            && model.ancestors(target).all(|group| group.id != source)
        {
            visible.connect(source, target, &edge.label, edge.kind, edge.problem);
        }
    }

    visible
}

/// Leaves out what shares a group with the focus, but isn't part of it.
pub fn focus_visible(model: &TopologyModel, focus: &BTreeSet<String>) -> TopologyModel {
    let on_the_way = groups_on_the_way(model, focus);
    let is_beside = |id: &str| !focus.contains(id) && model.ancestors(id).any(|group| on_the_way.contains(&group.id));

    TopologyModel {
        items: model
            .items
            .iter()
            .filter(|item| !is_beside(&item.id))
            .cloned()
            .collect(),
        edges: model
            .edges
            .iter()
            .filter(|edge| !is_beside(&edge.source) && !is_beside(&edge.target))
            .cloned()
            .collect(),
    }
}

/// The groups that hold something in focus.
fn groups_on_the_way(model: &TopologyModel, focus: &BTreeSet<String>) -> BTreeSet<String> {
    model
        .items
        .iter()
        .filter(|item| focus.contains(&item.id))
        .filter_map(|item| item.parent_id.clone())
        .collect()
}
