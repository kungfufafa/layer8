use std::collections::BTreeSet;

use laravel::numeric::Decimal;
use laravel::time::Timestamp;
use serde::Serialize;
use serde_json::{Value, json};

use crate::graph::{Graph, Path, Problem, ProjectCost};
use crate::models::{
    ComputeNode, Domain, EntityKey, EntityType, FieldState, Hop, Lifecycle, Project, ServerConnection, Subdomain,
    Subscription,
};
use crate::sources::Specs;

/// What pickers, search, and links need to know about an entity.
#[derive(Clone, Debug, Serialize)]
pub struct Listing {
    pub entity_type: EntityType,
    pub id: u64,
    pub label: String,
    pub lifecycle: Option<Lifecycle>,
    pub projects: BTreeSet<u64>,
    pub client_id: Option<u64>,
}

/// An entity that another one points at, or that points at it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Connection {
    pub via: &'static str,
    pub outgoing: bool,
    pub entity: EntityKey,
}

/// What a server has, and who said so.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct KnownSpecs<'a> {
    #[serde(flatten)]
    pub specs: &'a Specs,
    pub source: &'a str,
    pub at: Timestamp,
}

impl Graph {
    pub fn directory(&self) -> Vec<Listing> {
        self.keys()
            .map(|key| Listing {
                entity_type: key.entity_type,
                id: key.id,
                label: self.label(key),
                lifecycle: self
                    .row(key)
                    .and_then(|row| serde_json::from_value(row["lifecycle"].clone()).ok()),
                projects: self.effective_projects(key).ids,
                client_id: match key.entity_type {
                    EntityType::Project => self.find::<Project>(key.id).map(|project| project.client_id),
                    _ => None,
                },
            })
            .collect()
    }

    pub fn connections(&self, key: EntityKey) -> Vec<Connection> {
        let outgoing = self.edges_from(key).map(|edge| Connection {
            via: edge.via,
            outgoing: true,
            entity: edge.to,
        });
        let incoming = self.edges_to(key).map(|edge| Connection {
            via: edge.via,
            outgoing: false,
            entity: edge.from,
        });

        outgoing.chain(incoming).collect()
    }

    pub fn not_applicable(&self, key: EntityKey) -> BTreeSet<&str> {
        self.field_states(key)
            .into_iter()
            .filter(|(_, state)| *state == FieldState::NotApplicable)
            .map(|(field, _)| field)
            .collect()
    }

    /// What is worked out for an entity rather than stored with it.
    pub fn facts(&self, key: EntityKey, paths: &[Path], problems: &[Problem]) -> Value {
        match key.entity_type {
            EntityType::Subdomain => {
                let path = paths.iter().find(|path| path.subdomain_id == key.id);
                let domain = self
                    .find::<Subdomain>(key.id)
                    .and_then(|subdomain| self.find::<Domain>(subdomain.domain_id?));

                json!({
                    "trace": path.map(|path| self.trace(path.clone(), problems)),
                    "care": domain.map(|domain| self.domain_care(domain)),
                    "monitor": self.monitor_of(key),
                })
            }
            EntityType::Domain => self.find::<Domain>(key.id).map_or(Value::Null, |domain| {
                json!({
                    "care": self.domain_care(domain),
                    "price": self.domain_price(domain),
                    "mail": self.mail_route(domain),
                })
            }),
            EntityType::Subscription => self.find::<Subscription>(key.id).map_or(
                Value::Null,
                |subscription| json!({ "billing": self.billing(subscription) }),
            ),
            EntityType::ComputeNode => self.find::<ComputeNode>(key.id).map_or(Value::Null, |server| {
                let subscriptions: Vec<_> = self.subscriptions_covering(server).map(EntityKey::from).collect();

                json!({
                    "coverage": self.coverage(server),
                    "subscriptions": subscriptions,
                    "specs": self.specs(server),
                    "connection": self.connection(server),
                    "monitor": self.monitor_of(key),
                })
            }),
            EntityType::Hop => json!({
                "tunnel": self.find::<Hop>(key.id).and_then(|hop| self.observed_tunnel(hop)),
            }),
            EntityType::Project => json!({ "cost": self.project_cost(key.id) }),
            EntityType::Client => json!({ "cost": self.client_cost(key.id) }),
            EntityType::DataStore => json!({ "monitor": self.monitor_of(key) }),
            _ => Value::Null,
        }
    }

    pub fn connection(&self, server: &ComputeNode) -> Option<&ServerConnection> {
        self.connections
            .iter()
            .find(|connection| connection.compute_node_id == server.id)
    }

    /// A server knows more about itself than its provider does, as long as it can be reached.
    pub fn specs(&self, server: &ComputeNode) -> Option<KnownSpecs<'_>> {
        let connection = self.connection(server);
        let own = connection.and_then(|connection| {
            Some(KnownSpecs {
                specs: &connection.specs,
                source: "SSH",
                at: connection.read_at?,
            })
        });

        if connection.is_some_and(|connection| connection.failure.is_none()) {
            return own;
        }

        let observed = self.accounts.iter().find_map(|account| {
            let mut servers = account.observation.servers.iter();
            let observed = servers.find(|observed| {
                self.observed_server(account, observed)
                    .is_some_and(|known| known.id == server.id)
            })?;

            Some(KnownSpecs {
                specs: &observed.specs,
                source: &account.name,
                at: account.synced_at?,
            })
        });

        observed.or(own)
    }

    pub fn client_cost(&self, client_id: u64) -> ProjectCost {
        let mut total = ProjectCost::default();

        for project in self.projects.iter().filter(|project| project.client_id == client_id) {
            let cost = self.project_cost(project.id);

            for (currency, amount) in cost.monthly {
                let sum: &mut Decimal = total.monthly.entry(currency).or_default();
                *sum += amount;
            }

            total.nearest_expiry = total.nearest_expiry.into_iter().chain(cost.nearest_expiry).min();
        }

        total
    }
}
