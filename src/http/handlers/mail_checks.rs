use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::{check_mail, check_mail_of};
use crate::graph::Graph;
use crate::http::inventory::toast;
use crate::models::{Clearance, EntityKey, EntityType, Lifecycle};
use crate::support::mail_services::MAIL_SERVICES;

pub async fn index() -> laravel::Result<Page> {
    let graph = Graph::visible().await?;
    let mut problems = graph.problems(&graph.paths());
    problems.retain(|problem| problem.entity.entity_type == EntityType::Domain);

    let domains: Vec<Value> = graph
        .domains
        .iter()
        .filter(|domain| domain.lifecycle != Lifecycle::Decommissioned)
        .map(|domain| {
            let key = EntityKey::from(domain);
            let problems: Vec<_> = problems.iter().filter(|problem| problem.entity == key).collect();

            json!({
                "id": domain.id,
                "name": domain.name,
                "registrar": graph.domain_care(domain).registrar,
                "route": graph.mail_route(domain),
                "problems": problems,
            })
        })
        .collect();

    Ok(inertia::render(
        "MailChecks/Index",
        props! { domains, "services" => &MAIL_SERVICES, "directory" => graph.directory() },
    ))
}

pub async fn store() -> laravel::Result<Redirect> {
    let failures = match Clearance::current()?.sees_every_client() {
        true => check_mail().await?,
        false => check_mail_of(Graph::visible().await?.domains_to_check()).await?,
    };

    toast(&match failures {
        0 => lang::get!("The email of every domain was checked."),
        failures => lang::choice!(
            failures,
            ":count domain couldn't be checked, because DNS can't be reached.",
            ":count domains couldn't be checked, because DNS can't be reached."
        ),
    })
}
