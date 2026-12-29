use laravel::model::{BelongsTo, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use serde::Deserialize;
use serde_json::Value;

use crate::models::Lifecycle;
use crate::models::entity::slug_from;

#[model(hooks)]
#[derive(Deserialize)]
pub struct Domain {
    pub id: u64,
    #[default]
    pub slug: String,
    pub name: String,
    pub auto_renew_method: Option<String>,
    pub nameservers: Option<String>,
    pub owner: Option<String>,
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
    pub subdomains: HasMany<Subdomain>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(Domain: name);

#[model(hooks)]
#[derive(Deserialize)]
pub struct Subdomain {
    pub id: u64,
    #[default]
    pub slug: String,
    pub hostname: String,
    pub domain_id: Option<u64>,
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
    pub domain: BelongsTo<Option<Domain>>,
    #[has_many]
    pub dns_records: HasMany<DnsRecord>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(Subdomain: hostname);

#[model(hooks)]
#[derive(Deserialize)]
pub struct DnsRecord {
    pub id: u64,
    #[default]
    pub slug: String,
    pub subdomain_id: u64,
    pub record_type: String,
    pub target: String,
    pub proxied: Option<bool>,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,

    #[belongs_to]
    pub subdomain: BelongsTo<Subdomain>,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(DnsRecord: subdomain_id -> Subdomain, record_type);

#[factory(Domain)]
pub struct DomainFactory;

impl DomainFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Domain> {
        create!(Domain {
            name: format!("{}.example", fake.unique().slug()),
        })
    }
}

#[factory(Subdomain)]
pub struct SubdomainFactory;

impl SubdomainFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Subdomain> {
        create!(Subdomain {
            hostname: format!("{}.example.com", fake.unique().slug()),
        })
    }
}
