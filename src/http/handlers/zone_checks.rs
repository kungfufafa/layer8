use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::{check_zones, check_zones_of};
use crate::graph::Graph;
use crate::http::inventory::toast;
use crate::models::{Clearance, Domain, Lifecycle, ZoneEdit};

/// How many edits of a domain are shown.
const SHOWN_EDITS: u64 = 20;

#[laravel::query]
pub struct ZoneQuery {
    domain: Option<u64>,
    /// Where the email of that domain belongs, when its records say several things.
    mailbox: Option<String>,
}

pub async fn index(Query(query): Query<ZoneQuery>) -> laravel::Result<Page> {
    let graph = Graph::visible().await?;
    let paths = graph.paths();
    let domains: Vec<Value> = graph
        .domains
        .iter()
        .filter(|domain| domain.lifecycle != Lifecycle::Decommissioned)
        .map(|domain| {
            let review = graph.review_zone(domain, None, &paths);
            let findings = review.as_ref().map(|review| &review.findings);

            json!({
                "id": domain.id,
                "name": domain.name,
                "dns_host": graph.domain_care(domain).dns_host,
                "account": review.as_ref().and_then(|review| review.account).map(|account| &account.name),
                "mail": review.as_ref().map(|review| &review.mail),
                "records": review.as_ref().map(|review| review.records.len()),
                "issues": findings.into_iter().flatten().map(|finding| json!({
                    "code": finding.code,
                    "kind": finding.kind,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();

    let shown = query.domain.and_then(|id| graph.find::<Domain>(id));
    let zone = match shown {
        Some(domain) => {
            let review = graph.review_zone(domain, query.mailbox.as_deref(), &paths);
            let account = review.as_ref().and_then(|review| review.account);

            Some(json!({
                "domain_id": domain.id,
                "account": account.map(|account| json!({ "name": account.name, "source": account.source })),
                "review": review,
                "edits": edits_of(domain).await?,
            }))
        }
        None => None,
    };

    Ok(inertia::render(
        "ZoneChecks/Index",
        props! { domains, zone, "directory" => graph.directory() },
    ))
}

pub async fn store() -> laravel::Result<Redirect> {
    let failures = match Clearance::current()?.sees_every_client() {
        true => check_zones().await?,
        false => check_zones_of(Graph::visible().await?.domains_to_check()).await?,
    };

    toast(&match failures {
        0 => lang::get!("The DNS of every domain was read."),
        failures => lang::choice!(
            failures,
            "The DNS of :count domain couldn't be read. What was found before is still shown.",
            "The DNS of :count domains couldn't be read. What was found before is still shown."
        ),
    })
}

async fn edits_of(domain: &Domain) -> laravel::Result<Vec<ZoneEdit>> {
    ZoneEdit::query()
        .filter(ZoneEdit::domain_id.eq(domain.id))
        .order_by(ZoneEdit::id.desc())
        .limit(SHOWN_EDITS)
        .get()
        .await
}
