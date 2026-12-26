use std::collections::{BTreeSet, HashSet};

use crate::graph::{Graph, Path};
use crate::models::{DataResource, DataStore, EntityKey, EntityType, RelationType, Workload};

/// The paths of the hostnames that belong to a client or project.
pub fn paths_in<'a>(graph: &Graph, paths: &'a [Path], scope: Option<EntityKey>) -> Vec<&'a Path> {
    let is_in_scope = scope_of(graph, scope);

    paths
        .iter()
        .filter(|path| {
            let subdomain = EntityType::Subdomain.key(path.subdomain_id);

            !graph.is_decommissioned(subdomain) && is_in_scope(subdomain)
        })
        .collect()
}

fn scope_of(graph: &Graph, scope: Option<EntityKey>) -> impl Fn(EntityKey) -> bool {
    let projects = scope.map(|scope| graph.effective_projects(scope).ids);

    move |key| {
        projects
            .as_ref()
            .is_none_or(|projects| !graph.effective_projects(key).ids.is_disjoint(projects))
    }
}

/// What is on the map.
pub(super) struct Shown {
    pub entities: HashSet<EntityKey>,
    /// The data stores, what is in them, and the external services.
    pub used: BTreeSet<EntityKey>,
}

impl Shown {
    /// What is in scope, what the requests to it pass on their way, what it calls and stores data
    /// in, and the servers all of that runs on.
    pub fn new(graph: &Graph, paths: &[&Path], scope: Option<EntityKey>) -> Self {
        let is_in_scope = scope_of(graph, scope);
        let mut entities: HashSet<_> = graph.keys().filter(|key| is_in_scope(*key)).collect();

        for path in paths {
            entities.extend(&path.reached);
            entities.extend(path.steps.iter().filter_map(|step| step.entity));
            entities.extend(
                path.address
                    .as_deref()
                    .and_then(|address| graph.server_near(address, EntityType::Subdomain.key(path.subdomain_id)))
                    .map(EntityKey::from),
            );
        }

        let deployments: Vec<_> = entities
            .iter()
            .filter(|key| key.entity_type == EntityType::Workload)
            .filter_map(|key| deployment_of(graph, *key))
            .collect();
        entities.extend(deployments);
        entities.retain(|key| !graph.is_decommissioned(*key));

        let used = used_by(graph, &entities);

        entities.extend(called_by(graph, &entities));
        entities.extend(servers_of(graph, &entities, &used));
        entities.retain(|key| !graph.is_decommissioned(*key));

        Self { entities, used }
    }
}

fn deployment_of(graph: &Graph, key: EntityKey) -> Option<EntityKey> {
    match key.entity_type {
        EntityType::Deployment => Some(key),
        EntityType::Workload => Some(EntityType::Deployment.key(graph.find::<Workload>(key.id)?.deployment_id)),
        _ => None,
    }
}

/// The data and external services that the shown apps use, and those in scope that no app uses.
fn used_by(graph: &Graph, entities: &HashSet<EntityKey>) -> BTreeSet<EntityKey> {
    let is_used = |key: EntityKey, rel_type| {
        let mut users = graph
            .relating(key, rel_type)
            .filter(|user| !graph.is_decommissioned(*user))
            .peekable();

        if users.peek().is_none() {
            return entities.contains(&key);
        }

        users.any(|user| deployment_of(graph, user).is_some_and(|user| entities.contains(&user)))
    };
    let is_current = |key: &EntityKey| !graph.is_decommissioned(*key);

    let resources: Vec<_> = graph
        .data_resources
        .iter()
        .filter(|resource| is_current(&(*resource).into()) && is_used((*resource).into(), RelationType::BindsTo))
        .collect();
    let services = graph
        .external_services
        .iter()
        .map(EntityKey::from)
        .filter(|service| is_current(service) && is_used(*service, RelationType::DependsOn));
    let is_empty = |store: &DataStore| {
        let mut inside = graph
            .data_resources
            .iter()
            .filter(|resource| resource.store_id == store.id);

        !inside.any(|resource: &DataResource| is_current(&resource.into()))
    };
    let stores = graph
        .data_stores
        .iter()
        .filter(|store| entities.contains(&(*store).into()) && is_empty(store))
        .map(EntityKey::from)
        .chain(
            resources
                .iter()
                .map(|resource| EntityType::DataStore.key(resource.store_id)),
        );

    with_replicas(graph, stores.collect())
        .into_iter()
        .chain(resources.iter().map(|resource| (*resource).into()))
        .chain(services)
        .filter(is_current)
        .collect()
}

fn with_replicas(graph: &Graph, stores: Vec<EntityKey>) -> BTreeSet<EntityKey> {
    let mut found = BTreeSet::new();
    let mut waiting = stores;

    while let Some(store) = waiting.pop() {
        if found.insert(store) {
            waiting.extend(graph.related(store, RelationType::ReplicaOf));
            waiting.extend(graph.relating(store, RelationType::ReplicaOf));
        }
    }

    found
}

/// The deployments that the shown ones call, with what they consist of.
fn called_by(graph: &Graph, entities: &HashSet<EntityKey>) -> Vec<EntityKey> {
    let called: HashSet<_> = entities
        .iter()
        .filter(|key| key.entity_type == EntityType::Deployment)
        .flat_map(|key| graph.related(*key, RelationType::DependsOn))
        .filter(|key| key.entity_type == EntityType::Deployment)
        .collect();

    called
        .into_iter()
        .flat_map(|deployment| {
            let workloads = graph
                .edges_to(deployment)
                .map(|edge| edge.from)
                .filter(|key| key.entity_type == EntityType::Workload);

            workloads.chain([deployment])
        })
        .collect()
}

fn servers_of(graph: &Graph, entities: &HashSet<EntityKey>, used: &BTreeSet<EntityKey>) -> Vec<EntityKey> {
    let hosts = entities.iter().flat_map(|key| match key.entity_type {
        EntityType::Hop | EntityType::Workload | EntityType::ComputeNode => graph.hosts_of(*key),
        _ => Vec::new(),
    });
    let of_stores = used
        .iter()
        .filter(|key| key.entity_type == EntityType::DataStore)
        .filter_map(|key| graph.find::<DataStore>(key.id))
        .flat_map(|store| graph.hosts_of_store(store));

    hosts
        .chain(of_stores)
        .flat_map(|host| graph.servers_of(host).into_iter().chain([host]))
        .map(EntityKey::from)
        .collect()
}
