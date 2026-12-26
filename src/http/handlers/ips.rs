use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{DatabaseRules, Rule, Rules};

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions};
use crate::models::{EntityType, Exposure, Ip, Network, network_scope};

#[laravel::input(fills = Ip)]
#[validate(authenticated, rules = Self::rules)]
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
    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let scope = network_scope(&self.address, self.network_id);
        let unique = Rule::unique(Ip::address).filter(Ip::network_scope.eq(scope));

        Ok(rules.field(
            "address",
            [if request.route_is(update) {
                unique.ignore_route::<Ip>("ip")
            } else {
                unique
            }],
        ))
    }
}

pub async fn index() -> laravel::Result<Page> {
    inventory::page(EntityType::Ip).await
}

pub async fn store(Valid(input): Valid<IpInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async { create!(Ip { ..&input }).await }).await
}

pub async fn update(mut ip: Ip, Valid(input): Valid<IpInput>) -> laravel::Result<Redirect> {
    inventory::updated((&ip).into(), &input.details, async { update!(ip { ..&input }).await }).await
}

pub async fn destroy(ip: Ip, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&ip, options).await
}
