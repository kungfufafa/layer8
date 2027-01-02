use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{DatabaseRules, Rule, Rules};

use crate::actions::{Details, Renewal, renew_domain};
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{Domain, EntityType, RelationType};
use crate::rules::{HostName, HttpLink, RegistrableDomain};

#[laravel::input(fills = Domain)]
#[validate(authenticated, rules = Self::rules)]
pub struct DomainInput {
    #[transform(lowercase)]
    #[validate(bail, required, max_length(253), HostName, RegistrableDomain, label = "domain")]
    name: String,
    #[validate(max_length(255))]
    auto_renew_method: Option<String>,
    #[validate(max_length(1000))]
    nameservers: Option<String>,
    #[validate(max_length(255))]
    owner: Option<String>,
    #[validate(max_length(2000), HttpLink, label = "runbook link")]
    runbook_url: Option<String>,
    #[validate(max_length(2000), HttpLink, label = "incident link")]
    incident_url: Option<String>,
    #[fill(skip)]
    renewal: Renewal,
    #[fill(skip)]
    details: Details,
}

impl DomainInput {
    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let unique = Rule::unique(Domain::name);

        Ok(rules.field(
            "name",
            [match inventory::edited(request, EntityType::Domain) {
                Some(id) => unique.ignore(id),
                None => unique,
            }],
        ))
    }

    async fn reject_taken(&self, id: Option<u64>) -> laravel::Result<()> {
        inventory::reject_taken(EntityType::Domain, id, ("name", "domain"), &self.name).await
    }
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Domain, table, &request).await
}

pub async fn store(Valid(input): Valid<DomainInput>) -> laravel::Result<Redirect> {
    let registrar = input.details.target(RelationType::RegisteredAt);

    let saved = inventory::created(&input.details, async {
        let domain = create!(Domain { ..&input }).await?;
        renew_domain(&domain, &input.renewal, registrar).await?;

        Ok(domain)
    })
    .await;

    inventory::or_taken(saved, input.reject_taken(None)).await
}

pub async fn update(mut domain: Domain, Valid(input): Valid<DomainInput>) -> laravel::Result<Redirect> {
    let registrar = input.details.target(RelationType::RegisteredAt);

    let saved = inventory::updated((&domain).into(), &input.details, async {
        update!(domain { ..&input }).await?;
        renew_domain(&domain, &input.renewal, registrar).await
    })
    .await;

    inventory::or_taken(saved, input.reject_taken(Some(domain.id))).await
}

pub async fn destroy(domain: Domain, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&domain, options).await
}
