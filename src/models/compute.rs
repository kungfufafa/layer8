use laravel::model::{BelongsTo, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::models::entity::slug_from;
use crate::models::{Deployment, Lifecycle, Provider};

#[model(hooks)]
#[derive(Deserialize)]
pub struct Environment {
    pub id: u64,
    #[default]
    pub slug: String,
    pub name: String,
    pub class: EnvironmentClass,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[has_many]
    pub deployments: HasMany<Deployment>,
    #[has_many]
    pub compute_nodes: HasMany<ComputeNode>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(Environment: name);

#[model(hooks)]
#[derive(Deserialize)]
pub struct ComputeNode {
    pub id: u64,
    #[default]
    pub slug: String,
    pub name: String,
    pub category: ComputeCategory,
    #[default]
    pub kind: String,
    pub environment_id: Option<u64>,
    pub host_type: Option<HostType>,
    pub provider_id: Option<u64>,
    /// What the provider calls it.
    pub provider_ref: Option<String>,
    pub location: Option<String>,
    pub site: Option<String>,
    pub ownership: Option<Ownership>,
    pub runbook_url: Option<String>,
    pub incident_url: Option<String>,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[belongs_to]
    pub environment: BelongsTo<Option<Environment>>,
    #[belongs_to]
    pub provider: BelongsTo<Option<Provider>>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(ComputeNode: name);

impl ComputeNode {
    pub fn recorded_public_ip(&self) -> Option<&str> {
        self.attributes["recorded_public_ip"].as_str()
    }

    /// Its attributes with another public IP. The rest stays, because a panel recognizes its server by that.
    pub fn attributes_at(&self, address: Option<&str>) -> Value {
        let mut attributes = self.attributes.clone();

        if let Some(address) = address {
            attributes["recorded_public_ip"] = json!(address);
        } else if let Some(attributes) = attributes.as_object_mut() {
            attributes.remove("recorded_public_ip");
        }

        attributes
    }

    /// Whether this is one machine, rather than a cluster or platform that is spread over several.
    pub fn is_machine(&self) -> bool {
        self.category == ComputeCategory::Host
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum EnvironmentClass {
    Prod,
    Nonprod,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ComputeCategory {
    Host,
    Cluster,
    ManagedPlatform,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum HostType {
    Vps,
    Vm,
    BareMetal,
    CloudInstance,
    ContainerHost,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Ownership {
    Paid,
    SelfOwned,
}

#[factory(Environment)]
pub struct EnvironmentFactory;

impl EnvironmentFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Environment> {
        create!(Environment {
            name: fake.unique().slug(),
            class: EnvironmentClass::Prod,
        })
    }
}
