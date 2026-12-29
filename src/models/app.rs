use laravel::model::{BelongsTo, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use serde::Deserialize;
use serde_json::Value;

use crate::models::entity::slug_from;
use crate::models::{Environment, Lifecycle};

#[model(hooks)]
#[derive(Deserialize)]
pub struct App {
    pub id: u64,
    #[default]
    pub slug: String,
    pub service_name: String,
    pub service_version: Option<String>,
    pub tier: Option<u8>,
    pub framework_kind: Option<String>,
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

    #[has_many]
    pub deployments: HasMany<Deployment>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(App: service_name);

#[model(hooks)]
#[derive(Deserialize)]
pub struct Deployment {
    pub id: u64,
    #[default]
    pub slug: String,
    pub app_id: u64,
    pub environment_id: u64,
    pub location: Option<String>,
    pub deployment_environment_name: Option<String>,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[belongs_to]
    pub app: BelongsTo<App>,
    #[belongs_to]
    pub environment: BelongsTo<Environment>,
    #[has_many]
    pub workloads: HasMany<Workload>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(Deployment: app_id -> App, environment_id -> Environment, location);

#[model(hooks)]
#[derive(Deserialize)]
pub struct Workload {
    pub id: u64,
    #[default]
    pub slug: String,
    pub deployment_id: u64,
    #[default]
    pub role: String,
    #[default]
    pub runtime_category: String,
    #[default]
    pub runtime_kind: String,
    pub listen_address: Option<String>,
    pub listen_port: Option<u16>,
    pub socket: Option<String>,
    pub instance_count: Option<u32>,
    /// The fewest instances that autoscaling leaves running.
    pub min_instances: Option<u32>,
    pub max_instances: Option<u32>,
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
    pub deployment: BelongsTo<Deployment>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(Workload: deployment_id -> Deployment, role);

impl Workload {
    /// Whether requests reach the workload, unlike a worker that only takes jobs from a queue.
    pub fn serves_requests(&self) -> bool {
        !matches!(self.role.as_str(), "worker" | "scheduler")
    }

    /// Whether a provider runs it wherever its visitors are, without a server or a port.
    pub fn is_at_edge(&self) -> bool {
        matches!(self.runtime_kind.as_str(), "cloudflare_worker" | "cloudflare_pages")
    }

    /// How many instances run at the quietest moment, if known.
    pub fn fewest_instances(&self) -> Option<u32> {
        self.min_instances.or(self.instance_count)
    }
}

#[factory(App)]
pub struct AppFactory;

impl AppFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<App> {
        create!(App {
            service_name: fake.unique().slug(),
        })
    }
}

#[factory(Deployment)]
pub struct DeploymentFactory;

impl DeploymentFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Deployment> {
        create!(Deployment {
            slug: fake.unique().slug(),
            app: App::factory(),
            environment: Environment::factory(),
        })
    }
}
