use serde::Serialize;

use crate::graph::{Graph, Path, Problem, ProblemCode, Severity};
use crate::models::{Deployment, Domain, EntityKey, EntityType, RelationType, Subdomain, Subscription, Workload};

const MAX_FINDINGS: usize = 8;

/// A hostname's path, together with the data and subscriptions it depends on.
#[derive(Clone, Debug, Serialize)]
pub struct Trace {
    #[serde(flatten)]
    pub path: Path,
    pub environment: Option<String>,
    /// The other workloads that requests are spread over.
    pub others: Vec<EntityKey>,
    pub data: Vec<EntityKey>,
    pub subscriptions: Vec<EntityKey>,
    pub findings: Vec<Problem>,
}

/// The problems along a path that its trace tells: those of its hostname, and tunnels down on the way.
pub fn findings<'a>(path: &'a Path, problems: &'a [Problem]) -> impl Iterator<Item = &'a Problem> {
    problems
        .iter()
        .filter(|problem| {
            let is_on_the_way = problem.code == ProblemCode::TunnelDown && path.reached.contains(&problem.entity);

            problem.severity != Severity::Info && (problem.host() == Some(path.host.as_str()) || is_on_the_way)
        })
        .take(MAX_FINDINGS)
}

impl Graph {
    pub fn trace(&self, path: Path, problems: &[Problem]) -> Trace {
        let workload = path.workload_id.and_then(|id| self.find::<Workload>(id));

        let data = workload.map_or_else(Vec::new, |workload| self.data_of(workload));
        let others = path
            .reached
            .iter()
            .filter(|key| key.entity_type == EntityType::Workload && Some(key.id) != path.workload_id)
            .copied()
            .collect();
        let subscriptions = self.subscriptions_of(&path).into_iter().map(EntityKey::from).collect();
        let findings = findings(&path, problems).cloned().collect();

        Trace {
            environment: workload
                .and_then(|workload| self.environment_of(workload.id))
                .map(|environment| environment.name.clone()),
            others,
            data,
            subscriptions,
            findings,
            path,
        }
    }

    /// The data a workload uses, itself or through its deployment.
    pub fn data_of(&self, workload: &Workload) -> Vec<EntityKey> {
        let deployment = EntityType::Deployment.key(workload.deployment_id);

        let mut data: Vec<_> = self
            .related(workload, RelationType::BindsTo)
            .chain(self.related(deployment, RelationType::BindsTo))
            .collect();
        data.sort();
        data.dedup();

        data
    }

    /// The subscriptions a hostname stops working without: its domain, servers, and internet line.
    pub fn subscriptions_of(&self, path: &Path) -> Vec<&Subscription> {
        let domain = self
            .find::<Subdomain>(path.subdomain_id)
            .and_then(|subdomain| self.find::<Domain>(subdomain.domain_id?))
            .and_then(|domain| self.domain_subscription(domain));
        let servers = path
            .servers
            .iter()
            .flat_map(|&id| self.subscriptions_covering(EntityType::ComputeNode.key(id)));
        let internet = path
            .address()
            .and_then(|address| self.ip_at(address, EntityType::Subdomain.key(path.subdomain_id)))
            .and_then(|ip| self.internet_subscription(ip));

        let mut subscriptions: Vec<_> = domain.into_iter().chain(servers).chain(internet).collect();
        subscriptions.sort_by_key(|subscription| subscription.id);
        subscriptions.dedup_by_key(|subscription| subscription.id);

        subscriptions
    }

    pub fn workloads_of(&self, deployment: &Deployment) -> impl Iterator<Item = &Workload> {
        self.workloads
            .iter()
            .filter(|workload| workload.deployment_id == deployment.id)
    }
}
