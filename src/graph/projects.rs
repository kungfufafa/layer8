use std::collections::{BTreeSet, HashSet};

use serde::Serialize;

use crate::graph::Graph;
use crate::models::{App, DataStore, Deployment, EntityKey, EntityType, Lifecycle, RelationType, Subdomain, Workload};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct EffectiveProjects {
    pub ids: BTreeSet<u64>,
    pub inherited: bool,
}

impl Graph {
    /// The projects an entity belongs to, inherited from its parent when it has none of its own.
    pub fn effective_projects(&self, entity: impl Into<EntityKey>) -> EffectiveProjects {
        let entity = entity.into();

        match entity.entity_type {
            EntityType::Project => EffectiveProjects {
                ids: BTreeSet::from([entity.id]),
                inherited: false,
            },
            EntityType::Client => EffectiveProjects {
                ids: self
                    .projects
                    .iter()
                    .filter(|project| project.client_id == entity.id)
                    .map(|project| project.id)
                    .collect(),
                inherited: false,
            },
            _ => self.projects_of(entity, &mut HashSet::new()),
        }
    }

    pub fn direct_projects(&self, entity: impl Into<EntityKey>) -> BTreeSet<u64> {
        self.related(entity, RelationType::BelongsToProject)
            .map(|project| project.id)
            .collect()
    }

    fn projects_of(&self, entity: EntityKey, seen: &mut HashSet<EntityKey>) -> EffectiveProjects {
        if !seen.insert(entity) {
            return EffectiveProjects::default();
        }

        let direct = self.direct_projects(entity);

        if !direct.is_empty() {
            return EffectiveProjects {
                ids: direct,
                inherited: false,
            };
        }

        let ids = self
            .project_parents(entity)
            .into_iter()
            .flat_map(|parent| self.projects_of(parent, seen).ids)
            .collect();

        EffectiveProjects { ids, inherited: true }
    }

    pub(super) fn project_parents(&self, entity: EntityKey) -> Vec<EntityKey> {
        let via = match entity.entity_type {
            EntityType::Subdomain => return self.subdomain_parents(entity.id),
            EntityType::App => return self.app_parents(entity.id),
            EntityType::DataStore => return self.data_store_parents(entity.id),
            EntityType::DnsRecord => "subdomain_id",
            EntityType::Deployment => "app_id",
            EntityType::Workload => "deployment_id",
            EntityType::DataResource => "store_id",
            EntityType::HopListener => "hop_id",
            EntityType::HopRule | EntityType::Certificate => "listener_id",
            EntityType::Ip => "network_id",
            EntityType::Hop | EntityType::ComputeNode => RelationType::RunsOn.name(),
            EntityType::Subscription => RelationType::Covers.name(),
            _ => return Vec::new(),
        };

        self.edges_from(entity)
            .filter(|edge| edge.via == via)
            .map(|edge| edge.to)
            .collect()
    }

    fn subdomain_parents(&self, id: u64) -> Vec<EntityKey> {
        let Some(subdomain) = self.find::<Subdomain>(id) else {
            return Vec::new();
        };

        let domain = subdomain.domain_id.map(|id| EntityType::Domain.key(id));

        if let Some(domain) = domain
            && !self.direct_projects(domain).is_empty()
        {
            return vec![domain];
        }

        self.apps
            .iter()
            .filter(|app| app.service_name.eq_ignore_ascii_case(&subdomain.hostname))
            .map(EntityKey::from)
            .collect()
    }

    /// The domains with a project that an app is at, by its own name or by the rules that lead to it.
    fn app_parents(&self, id: u64) -> Vec<EntityKey> {
        let Some(app) = self.find::<App>(id) else {
            return Vec::new();
        };
        let is_own = |workload_id: Option<u64>| {
            workload_id
                .and_then(|id| self.find::<Workload>(id))
                .and_then(|workload| self.find::<Deployment>(workload.deployment_id))
                .is_some_and(|deployment| deployment.app_id == id)
        };
        let hosts: Vec<&str> = self
            .rules
            .iter()
            .filter(|rule| rule.lifecycle == Lifecycle::Active && is_own(rule.target_workload_id))
            .filter_map(|rule| rule.match_host.as_deref())
            .chain([app.service_name.as_str()])
            .collect();
        let domains: BTreeSet<EntityKey> = self
            .subdomains
            .iter()
            .filter(|subdomain| hosts.iter().any(|host| subdomain.hostname.eq_ignore_ascii_case(host)))
            .filter_map(|subdomain| Some(EntityType::Domain.key(subdomain.domain_id?)))
            .filter(|domain| !self.direct_projects(*domain).is_empty())
            .collect();

        domains.into_iter().collect()
    }

    fn data_store_parents(&self, id: u64) -> Vec<EntityKey> {
        self.find::<DataStore>(id)
            .map(|store| self.hosts_of_store(store))
            .unwrap_or_default()
            .into_iter()
            .map(EntityKey::from)
            .filter(|server| !self.direct_projects(*server).is_empty())
            .collect()
    }
}
