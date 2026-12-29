use serde_json::{Map, Value};

use crate::graph::Graph;
use crate::models::{
    App, Certificate, Client, ComputeNode, DataResource, DataStore, Deployment, DnsRecord, Domain, EntityKey,
    EntityType, Environment, ExternalService, Hop, HopListener, HopRule, Ip, Lifecycle, Network, Person, Policy,
    Project, Provider, Subdomain, Subscription, Team, Workload,
};

impl Graph {
    /// What a kind is called on the lists that people pick from.
    pub fn name_of_kind(&self, category: &str, kind: &str) -> String {
        self.kinds
            .iter()
            .find(|known| known.category == category && known.kind == kind)
            .map_or_else(|| kind.replace('_', " "), |known| known.label.clone())
    }

    /// The label of a new item of a kind that links to its own kind, from what its form sends, so that a row
    /// of a file can name what another row adds.
    pub fn label_of_form(&self, entity_type: EntityType, form: &Map<String, Value>) -> Option<String> {
        let text = |field: &str| form.get(field)?.as_str().filter(|text| !text.is_empty());
        let label =
            |entity_type: EntityType, field: &str| Some(self.label(entity_type.key(form.get(field)?.as_u64()?)));

        match entity_type {
            EntityType::ComputeNode | EntityType::DataStore => text("name").map(str::to_owned),
            EntityType::Deployment => Some(deployment_label(
                &label(EntityType::App, "app_id")?,
                &label(EntityType::Environment, "environment_id")?,
                text("location"),
            )),
            _ => None,
        }
    }

    /// The name people know an entity by, built from its parents when it has no name of its own.
    pub fn label(&self, key: EntityKey) -> String {
        self.known_label(key).unwrap_or_else(|| self.unknown_label(key))
    }

    fn known_label(&self, key: EntityKey) -> Option<String> {
        let id = key.id;

        Some(match key.entity_type {
            EntityType::Domain => self.find::<Domain>(id)?.name.clone(),
            EntityType::Subdomain => self.find::<Subdomain>(id)?.hostname.clone(),
            EntityType::DnsRecord => {
                let record = self.find::<DnsRecord>(id)?;
                let host = self.label(EntityType::Subdomain.key(record.subdomain_id));
                format!("{host} {}", record.record_type)
            }
            EntityType::Ip => {
                let ip = self.find::<Ip>(id)?;
                let looks_alike = self
                    .ips
                    .iter()
                    .any(|other| other.id != ip.id && other.address == ip.address);
                let network = || {
                    ip.network_id
                        .and_then(|id| self.find::<Network>(id))
                        .map(|network| &network.name)
                };
                let client = || {
                    let client = self
                        .direct_projects(ip)
                        .iter()
                        .filter_map(|&id| self.find::<Project>(id))
                        .map(|project| project.client_id)
                        .min()?;
                    self.find::<Client>(client).map(|client| &client.name)
                };

                match looks_alike.then(|| network().or_else(client)).flatten() {
                    Some(place) => format!("{} ({place})", ip.address),
                    None => ip.address.clone(),
                }
            }
            EntityType::Network => self.find::<Network>(id)?.name.clone(),
            EntityType::Hop => self.find::<Hop>(id)?.name.clone(),
            EntityType::HopListener => {
                let listener = self.find::<HopListener>(id)?;
                let hop = self.label(EntityType::Hop.key(listener.hop_id));
                // A load balancer listens on the same port at each of its addresses, so those tell them apart...
                let is_balanced = self.find::<Hop>(listener.hop_id).is_some_and(Hop::is_load_balancer);
                let is_shared = is_balanced
                    && self.listeners.iter().any(|other| {
                        other.hop_id == listener.hop_id
                            && other.id != listener.id
                            && other.port == listener.port
                            && other.lifecycle != Lifecycle::Decommissioned
                    });
                let ip = listener.ip_id.filter(|_| is_shared).and_then(|id| self.find::<Ip>(id));

                match (ip, listener.port) {
                    (Some(ip), Some(port)) if ip.address.contains(':') => format!("{hop} [{}]:{port}", ip.address),
                    (Some(ip), Some(port)) => format!("{hop} {}:{port}", ip.address),
                    (None, Some(port)) => format!("{hop} :{port}"),
                    (_, None) => hop,
                }
            }
            EntityType::HopRule => {
                let rule = self.find::<HopRule>(id)?;
                let host = rule.match_host.as_deref().unwrap_or("*");
                let path = rule.match_path.as_deref().unwrap_or_default();
                let listener = self.label(EntityType::HopListener.key(rule.listener_id));
                format!("{host}{path} @ {listener}")
            }
            EntityType::Certificate => {
                let certificate = self.find::<Certificate>(id)?;

                match certificate.hostnames.as_str() {
                    "" => certificate.slug.clone(),
                    hostnames => hostnames.to_owned(),
                }
            }
            EntityType::ComputeNode => self.find::<ComputeNode>(id)?.name.clone(),
            EntityType::App => self.find::<App>(id)?.service_name.clone(),
            EntityType::Deployment => {
                let deployment = self.find::<Deployment>(id)?;
                let app = self.label(EntityType::App.key(deployment.app_id));
                let environment = self.label(EntityType::Environment.key(deployment.environment_id));

                deployment_label(&app, &environment, deployment.location.as_deref())
            }
            EntityType::Workload => {
                let workload = self.find::<Workload>(id)?;
                let deployment = self.label(EntityType::Deployment.key(workload.deployment_id));
                format!("{deployment} {}", workload.role)
            }
            EntityType::DataStore => self.find::<DataStore>(id)?.name.clone(),
            EntityType::DataResource => {
                let resource = self.find::<DataResource>(id)?;
                let store = self.label(EntityType::DataStore.key(resource.store_id));
                format!("{store} / {}", resource.name)
            }
            EntityType::ExternalService => self.find::<ExternalService>(id)?.name.clone(),
            EntityType::Policy => self.find::<Policy>(id)?.name.clone(),
            EntityType::Provider => self.find::<Provider>(id)?.name.clone(),
            EntityType::Subscription => {
                let subscription = self.find::<Subscription>(id)?;

                match subscription.plan_name.as_str() {
                    "" => subscription.slug.clone(),
                    plan => plan.to_owned(),
                }
            }
            EntityType::Client => self.find::<Client>(id)?.name.clone(),
            EntityType::Project => {
                let project = self.find::<Project>(id)?;
                let client = self.label(EntityType::Client.key(project.client_id));

                if client == project.name {
                    client
                } else {
                    format!("{client} / {}", project.name)
                }
            }
            EntityType::Environment => self.find::<Environment>(id)?.name.clone(),
            EntityType::Team => self.find::<Team>(id)?.name.clone(),
            EntityType::Person => self.find::<Person>(id)?.name.clone(),
        })
    }
}

fn deployment_label(app: &str, environment: &str, location: Option<&str>) -> String {
    match location {
        Some(location) => format!("{app} ({environment}, {location})"),
        None => format!("{app} ({environment})"),
    }
}
