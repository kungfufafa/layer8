use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{DatabaseRules, Rule, Rules};

use crate::actions::{Details, parent_domain};
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{EntityType, RelationType, Subdomain};
use crate::rules::{HostName, HttpLink, UnderRegistrableDomain};

#[laravel::input(fills = Subdomain)]
#[validate(authenticated, rules = Self::rules)]
pub struct SubdomainInput {
    #[transform(lowercase)]
    #[validate(
        bail,
        required,
        max_length(253),
        HostName,
        UnderRegistrableDomain,
        label = "subdomain"
    )]
    hostname: String,
    #[validate(max_length(2000), HttpLink, label = "runbook link")]
    runbook_url: Option<String>,
    #[validate(max_length(2000), HttpLink, label = "incident link")]
    incident_url: Option<String>,
    #[fill(skip)]
    details: Details,
}

impl SubdomainInput {
    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let unique = Rule::unique(Subdomain::hostname);

        Ok(rules.field(
            "hostname",
            [match inventory::edited(request, EntityType::Subdomain) {
                Some(id) => unique.ignore(id),
                None => unique,
            }],
        ))
    }

    async fn reject_taken(&self, id: Option<u64>) -> laravel::Result<()> {
        inventory::reject_taken(EntityType::Subdomain, id, ("hostname", "subdomain"), &self.hostname).await
    }

    async fn domain_id(&self) -> laravel::Result<Option<u64>> {
        let projects = self.details.targets(RelationType::BelongsToProject).unwrap_or_default();

        Ok(parent_domain(&self.hostname, &projects).await?.map(|domain| domain.id))
    }
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Subdomain, table, &request).await
}

async fn insert(input: &SubdomainInput) -> laravel::Result<Subdomain> {
    let domain_id = input.domain_id().await?;

    create!(Subdomain { domain_id, ..input }).await
}

pub(crate) async fn create_from(input: &SubdomainInput) -> laravel::Result<Subdomain> {
    inventory::save_new_entity(&input.details, insert(input)).await
}

pub async fn store(Valid(input): Valid<SubdomainInput>) -> laravel::Result<Redirect> {
    let saved = inventory::created(&input.details, insert(&input)).await;

    inventory::or_taken(saved, input.reject_taken(None)).await
}

pub async fn update(mut subdomain: Subdomain, Valid(input): Valid<SubdomainInput>) -> laravel::Result<Redirect> {
    let saved = inventory::updated((&subdomain).into(), &input.details, async {
        let domain_id = input.domain_id().await?;

        update!(subdomain { domain_id, ..&input }).await
    })
    .await;

    inventory::or_taken(saved, input.reject_taken(Some(subdomain.id))).await
}

pub async fn destroy(subdomain: Subdomain, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&subdomain, options).await
}
