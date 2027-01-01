use std::collections::{BTreeSet, HashMap, HashSet};

use serde::Serialize;

use crate::graph::{Graph, Path, Problem};
use crate::models::{ComputeNode, EntityKey, EntityType, RelationType, Workload};
use crate::topology::build::{count_items, host_id};
use crate::topology::draft::Draft;
use crate::topology::scope::paths_in;
use crate::topology::{
    DNS_GROUP, INTERNET, Items, TopologyEdge, TopologyItem, TopologyLayer, TopologyModel, build_topology,
};

/// What someone is looking at on the map.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub scope: Option<EntityKey>,
    pub open: BTreeSet<String>,
    pub hidden: BTreeSet<TopologyLayer>,
    pub focus: Option<Focus>,
    /// Whether to open the groups on the way to the focus, and no others.
    pub reveal: bool,
    /// Whether to keep only the items and ways that a problem is on.
    pub problems_only: bool,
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

pub fn view(graph: &Graph, all_paths: &[Path], problems: &[Problem], selection: &Selection) -> View {
    let mut model = build_topology(graph, all_paths, problems, selection.scope);
    let paths = paths_in(graph, all_paths, selection.scope);
    if selection.problems_only {
        model = only_problems(model, graph, all_paths, &paths);
    }
    let node = match &selection.focus {
        Some(Focus::Node(id)) => inside(&model, graph, id),
        _ => BTreeSet::new(),
    };
    let focus = match &selection.focus {
        Some(Focus::Subdomain(id)) => paths
            .iter()
            .find(|path| path.subdomain_id == *id)
            .filter(|path| {
                !selection.problems_only
                    || model
                        .items
                        .iter()
                        .any(|item| item.layer == TopologyLayer::Dns && !item.group && item.title == path.host)
            })
            .map(|path| focus_ids(&model, graph, path)),
        _ => (!node.is_empty()).then(|| {
            let items = Items::of(&model);
            let nameless = graph.nameless_ways(all_paths);
            let ways = paths.iter().map(|path| focus_ids(&model, graph, path)).chain(
                nameless
                    .iter()
                    .map(|way| items.with_ancestors(passed(&model, graph, way))),
            );

            path_through(&model, ways, &node)
        }),
    };
    let open = match &focus {
        Some(focus) if selection.reveal => {
            let mut open = groups_on_the_way(&model, focus);
            // All of what is in a group is in focus with it, which it says better when it stays closed...
            open.retain(|group| !node.contains(group.as_str()));
            open
        }
        _ => selection.open.clone(),
    };

    let model = match &focus {
        Some(focus) => focus_visible(&model, focus),
        None => model,
    };
    let visible = collapse_model(&model, &open, &selection.hidden);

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
    let server_at_address = path
        .address()
        .filter(|_| path.servers.is_empty())
        .and_then(|address| graph.server_near(address, EntityType::Subdomain.key(path.subdomain_id)))
        .map(|server| server.id);
    let servers = path.servers.iter().copied().chain(server_at_address).map(host_id);

    Items::of(model).with_ancestors(
        [INTERNET, DNS_GROUP]
            .map(str::to_owned)
            .into_iter()
            .chain(passed(model, graph, &path.reached))
            .chain(servers),
    )
}

/// What stands for the things that requests reach, with everything that those need in turn.
fn passed(model: &TopologyModel, graph: &Graph, reached: &BTreeSet<EntityKey>) -> Vec<String> {
    let apps: Vec<_> = reached
        .iter()
        .filter(|key| key.entity_type == EntityType::Workload)
        .filter_map(|key| graph.find::<Workload>(key.id))
        .flat_map(|workload| nodes_of(model, graph, workload))
        .collect();
    let needed = follow(model, &apps, |edge| Some((&edge.source, &edge.target)));
    let on_the_way = model.items.iter().filter(|item| is_passed(item)).filter_map(|item| {
        let key = item.entity_type?.key(item.entity_id?);

        reached.contains(&key).then_some(item.id.as_str())
    });
    let servers = reached
        .iter()
        .filter(|key| key.entity_type == EntityType::ComputeNode)
        .map(|key| host_id(key.id));

    needed
        .into_iter()
        .chain(on_the_way)
        .map(str::to_owned)
        .chain(servers)
        .collect()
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

/// A node with everything in it. A cluster is in each of the machines that it's spread over.
fn inside<'a>(model: &'a TopologyModel, graph: &Graph, id: &str) -> BTreeSet<&'a str> {
    let clusters_on = |item: &TopologyItem| -> Vec<String> {
        let server = item
            .entity_id
            .filter(|_| item.entity_type == Some(EntityType::ComputeNode));

        server
            .into_iter()
            .flat_map(|id| graph.relating(EntityType::ComputeNode.key(id), RelationType::RunsOn))
            .filter_map(|key| {
                graph
                    .find::<ComputeNode>(key.id)
                    .filter(|_| key.entity_type == EntityType::ComputeNode)
            })
            .map(|guest| host_id(guest.id))
            .collect()
    };
    let mut found = BTreeSet::new();
    let mut waiting: Vec<_> = model.item(id).into_iter().collect();

    while let Some(item) = waiting.pop() {
        if found.insert(item.id.as_str()) {
            let guests = clusters_on(item);

            waiting.extend(
                model
                    .items
                    .iter()
                    .filter(|other| other.parent_id.as_ref() == Some(&item.id) || guests.contains(&other.id)),
            );
        }
    }

    found
}

/// Everything that needs one of the nodes, and everything that they need in turn. An address or a proxy
/// leads to more than that, so of those only the ones that the affected requests pass count.
fn path_through(
    model: &TopologyModel,
    ways: impl Iterator<Item = BTreeSet<String>>,
    nodes: &BTreeSet<&str>,
) -> BTreeSet<String> {
    let items = Items::of(model);
    let affected: Vec<_> = ways
        .filter(|way| nodes.iter().any(|node| way.contains(*node)))
        .collect();
    let on_the_way: HashSet<&str> = affected.iter().flatten().map(String::as_str).collect();
    let counts = |edge: &TopologyEdge| {
        let (source, target) = (edge.source.as_str(), edge.target.as_str());
        let is_shared = items.get(source).is_some_and(is_passed);

        !is_shared
            || nodes.contains(source)
            || nodes.contains(target)
            || (on_the_way.contains(source) && on_the_way.contains(target))
    };
    let records = affected.iter().flatten().map(String::as_str).filter(|id| {
        items
            .get(id)
            .is_some_and(|item| item.entity_type == Some(EntityType::DnsRecord))
    });
    let nodes: Vec<_> = nodes.iter().copied().collect();
    let entrances: Vec<_> = nodes.iter().copied().chain(records).collect();
    let before = follow(model, &entrances, |edge| {
        counts(edge).then_some((&edge.target, &edge.source))
    });
    let after = follow(model, &nodes, |edge| {
        counts(edge).then_some((&edge.source, &edge.target))
    });

    items.with_ancestors(before.into_iter().chain(after).map(str::to_owned))
}

fn is_passed(item: &TopologyItem) -> bool {
    matches!(
        item.entity_type,
        Some(EntityType::DnsRecord | EntityType::Ip | EntityType::Hop)
    )
}

fn follow<'a>(
    model: &'a TopologyModel,
    ids: &[&'a str],
    direct: impl Fn(&'a TopologyEdge) -> Option<(&'a String, &'a String)>,
) -> BTreeSet<&'a str> {
    let mut next: HashMap<&str, Vec<&str>> = HashMap::new();

    for (from, to) in model.edges.iter().filter_map(direct) {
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

/// The items and lines that a problem is on, with the ways that lead to them and the groups around them.
fn only_problems(mut model: TopologyModel, graph: &Graph, all_paths: &[Path], paths: &[&Path]) -> TopologyModel {
    let mut seeds = BTreeSet::new();
    for item in model.items.iter().filter(|item| item.problem) {
        seeds.extend(inside(&model, graph, &item.id).into_iter().map(str::to_owned));
    }
    // Only the target of a bad rule belongs to the fault, so healthy hostnames sharing the proxy stay out...
    for edge in model.edges.iter().filter(|edge| edge.problem) {
        seeds.extend(inside(&model, graph, &edge.target).into_iter().map(str::to_owned));
    }

    let kept = if seeds.is_empty() {
        BTreeSet::new()
    } else {
        let nameless = graph.nameless_ways(all_paths);
        let ways: Vec<_> = {
            let items = Items::of(&model);
            paths
                .iter()
                .map(|path| focus_ids(&model, graph, path))
                .chain(
                    nameless
                        .iter()
                        .map(|way| items.with_ancestors(passed(&model, graph, way))),
                )
                .collect()
        };
        let nodes: BTreeSet<&str> = seeds.iter().map(String::as_str).collect();
        let mut kept = path_through(&model, ways.into_iter(), &nodes);
        // A store or a line with a problem may sit on no hostname, and still belongs on the map with its groups...
        kept.extend(Items::of(&model).with_ancestors(seeds.iter().cloned()));
        kept
    };

    model.items.retain(|item| kept.contains(&item.id));
    model
        .edges
        .retain(|edge| kept.contains(&edge.source) && kept.contains(&edge.target));
    count_items(&mut model, |_| true);

    model
}

/// Hides the layers that are turned off and what is inside closed groups. Lines to something hidden
/// go to the nearest group around it that is still visible.
pub fn collapse_model(
    model: &TopologyModel,
    open: &BTreeSet<String>,
    hidden: &BTreeSet<TopologyLayer>,
) -> TopologyModel {
    let items = Items::of(model);
    let mut troubled_groups: HashSet<&str> = HashSet::new();
    for item in model.items.iter().filter(|other| other.problem) {
        for group in items.ancestors(&item.id) {
            troubled_groups.insert(group.id.as_str());
        }
    }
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
        if item.group && !open.contains(&item.id) {
            item.problem |= troubled_groups.contains(item.id.as_str());
        }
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
    // Where the way ends at a server, anything on it can be what answers...
    let is_beside = |id: &str| {
        !focus.contains(id)
            && items
                .ancestors(id)
                .find(|group| focus.contains(&group.id))
                .is_some_and(|group| on_the_way.contains(&group.id))
    };

    let mut visible = TopologyModel {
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
    };
    count_items(&mut visible, |item| on_the_way.contains(&item.id));

    visible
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
