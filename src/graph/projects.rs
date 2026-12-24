use std::collections::{BTreeSet, HashSet};

use serde::Serialize;

use crate::graph::Graph;
use crate::models::{App, DataStore, EntityKey, EntityType, RelationType, Subdomain};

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

    fn app_parents(&self, id: u64) -> Vec<EntityKey> {
        let Some(app) = self.find::<App>(id) else {
            return Vec::new();
        };
        let Some(domain) = self
            .subdomains
            .iter()
            .find(|subdomain| subdomain.hostname.eq_ignore_ascii_case(&app.service_name))
            .and_then(|subdomain| subdomain.domain_id)
            .map(|id| EntityType::Domain.key(id))
        else {
            return Vec::new();
        };

        if self.direct_projects(domain).is_empty() {
            Vec::new()
        } else {
            vec![domain]
        }
    }

    fn data_store_parents(&self, id: u64) -> Vec<EntityKey> {
        let server_id = self
            .backup_plans
            .iter()
            .find(|plan| plan.data_store_id == id)
            .map(|plan| plan.compute_node_id)
            .or_else(|| self.find::<DataStore>(id)?.attributes["server_id"].as_u64());
        let Some(server) = server_id.map(|id| EntityType::ComputeNode.key(id)) else {
            return Vec::new();
        };

        if self.direct_projects(server).is_empty() {
            Vec::new()
        } else {
            vec![server]
        }
    }
}
