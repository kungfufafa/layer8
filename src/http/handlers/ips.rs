use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions};
use crate::models::{EntityType, Exposure, Ip, Network, RelationType, address_scope, client_of_projects};

#[laravel::input(fills = Ip)]
#[validate(authenticated)]
pub struct IpInput {
    #[transform(lowercase)]
    #[validate(bail, required, ip, label = "IP address")]
    address: String,
    #[validate(exists(Network::id), label = "network")]
    network_id: Option<u64>,
    exposure: Option<Exposure>,
    #[fill(skip)]
    details: Details,
}

impl IpInput {
    /// Refuses an address where another one already is, as it will be with the project that it's given.
    async fn refuse_taken(&self, ip: Option<&Ip>) -> laravel::Result<()> {
        let projects = self.details.targets(RelationType::BelongsToProject);
        let client = match (projects, ip) {
            (Some(projects), _) => {
                client_of_projects(projects.iter().map(|project| project.id).collect(), None).await?
            }
            (None, Some(ip)) => Ip::client_of(ip.id, None).await?,
            (None, None) => None,
        };
        let scope = address_scope(&self.address, self.network_id, client);

        Ip::refuse_taken(ip.map(|ip| ip.id), &self.address, scope, "address").await
    }
}

pub async fn index() -> laravel::Result<Page> {
    inventory::page(EntityType::Ip).await
}

pub async fn store(Valid(input): Valid<IpInput>) -> laravel::Result<Redirect> {
    input.refuse_taken(None).await?;

    inventory::created(&input.details, async { create!(Ip { ..&input }).await }).await
}

pub async fn update(mut ip: Ip, Valid(input): Valid<IpInput>) -> laravel::Result<Redirect> {
    input.refuse_taken(Some(&ip)).await?;

    inventory::updated((&ip).into(), &input.details, async { update!(ip { ..&input }).await }).await
}

pub async fn destroy(ip: Ip, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&ip, options).await
}
