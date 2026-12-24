use std::collections::{BTreeSet, HashMap};

use serde::Serialize;

use crate::graph::{Graph, Path, Problem};
use crate::models::{EntityKey, EntityType, Workload};
use crate::topology::build::host_id;
use crate::topology::draft::Draft;
use crate::topology::scope::paths_in;
use crate::topology::{DNS_GROUP, INTERNET, Items, TopologyEdge, TopologyLayer, TopologyModel, build_topology};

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

/// Everything a request for a hostname can pass, from the internet to the apps and servers it ends up
/// at, with the apps, data, and services that those need in turn.
pub fn focus_ids(model: &TopologyModel, graph: &Graph, path: &Path) -> BTreeSet<String> {
    let apps: Vec<_> = path
        .reached
        .iter()
        .filter(|key| key.entity_type == EntityType::Workload)
        .filter_map(|key| graph.find::<Workload>(key.id))
        .flat_map(|workload| nodes_of(model, graph, workload))
        .collect();
    let needed = follow(model, &apps, |edge| (&edge.source, &edge.target));
    let on_the_way = model.items.iter().filter_map(|item| {
        let key = item.entity_type?.key(item.entity_id?);
        let is_passed = matches!(
            key.entity_type,
            EntityType::DnsRecord | EntityType::Ip | EntityType::Hop
        );

        (is_passed && path.reached.contains(&key)).then_some(item.id.as_str())
    });
    let server_at_address = path
        .address
        .as_deref()
        .filter(|_| path.servers.is_empty())
        .and_then(|address| graph.server_at(address))
        .map(|server| server.id);
    let servers = path.servers.iter().copied().chain(server_at_address).map(host_id);

    Items::of(model).with_ancestors(
        [INTERNET, DNS_GROUP]
            .into_iter()
            .chain(needed)
            .chain(on_the_way)
            .map(str::to_owned)
            .chain(servers),
    )
}

/// The nodes that stand for a workload, one on every server it runs on.
fn nodes_of<'a>(model: &'a TopologyModel, graph: &Graph, workload: &Workload) -> Vec<&'a str> {
    let hosts: Vec<_> = graph.hosts_of(workload).iter().map(|host| host_id(host.id)).collect();

    model
        .items
        .iter()
        .filter(|item| {
            item.entity_type == Some(EntityType::Deployment) && item.entity_id == Some(workload.deployment_id)
        })
        .filter(|item| item.parent_id.as_ref().is_none_or(|parent| hosts.contains(parent)))
        .map(|item| item.id.as_str())
        .collect()
}

/// Everything that leads to a node, and everything that it needs in turn.
pub fn path_through(model: &TopologyModel, id: &str) -> BTreeSet<String> {
    let before = follow(model, &[id], |edge| (&edge.target, &edge.source));
    let after = follow(model, &[id], |edge| (&edge.source, &edge.target));

    Items::of(model).with_ancestors(before.into_iter().chain(after).map(str::to_owned))
}

fn follow<'a>(
    model: &'a TopologyModel,
    ids: &[&'a str],
    direct: impl Fn(&'a TopologyEdge) -> (&'a String, &'a String),
) -> BTreeSet<&'a str> {
    let mut next: HashMap<&str, Vec<&str>> = HashMap::new();

    for edge in &model.edges {
        let (from, to) = direct(edge);
        next.entry(from).or_default().push(to);
    }

    let mut reached = BTreeSet::new();
    let mut waiting = ids.to_vec();

    while let Some(current) = waiting.pop() {
        if reached.insert(current) {
            waiting.extend(next.get(current).into_iter().flatten());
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
    let items = Items::of(model);
    let stand_in = |id: &str| -> Option<&str> {
        let item = items.get(id)?;
        let mut around: Vec<_> = items.ancestors(id).collect();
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
    let is_inside = |id: &str, group: &str| items.ancestors(id).any(|around| around.id == group);
    let mut visible = Draft::default();

    for item in model.items.iter().filter(|item| stand_in(&item.id) == Some(&item.id)) {
        let mut item = item.clone();
        item.parent_id = item.parent_id.as_deref().and_then(stand_in).map(str::to_owned);
        visible.add(item);
    }

    for edge in &model.edges {
        if let (Some(source), Some(target)) = (stand_in(&edge.source), stand_in(&edge.target))
            && source != target
            && !is_inside(source, target)
            && !is_inside(target, source)
        {
            visible.connect(source, target, &edge.label, edge.kind, edge.problem);
        }
    }

    visible.model
}

/// Leaves out what shares a group with the focus, but isn't part of it.
pub fn focus_visible(model: &TopologyModel, focus: &BTreeSet<String>) -> TopologyModel {
    let on_the_way = groups_on_the_way(model, focus);
    let items = Items::of(model);
    let is_beside = |id: &str| !focus.contains(id) && items.ancestors(id).any(|group| on_the_way.contains(&group.id));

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
