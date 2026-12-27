use laravel::inertia::{self, Page, props};
use serde_json::{Value, json};

use crate::graph::Graph;
use crate::models::{Lifecycle, RelationType};

pub async fn index() -> laravel::Result<Page> {
    let graph = Graph::visible().await?;

    let subscriptions: Vec<Value> = graph
        .running_subscriptions()
        .map(|subscription| {
            let covers: Vec<_> = graph.related(subscription, RelationType::Covers).collect();

            json!({
                "id": subscription.id,
                "label": graph.label(subscription.into()),
                "provider_id": subscription.provider_id,
                "expires_on": subscription.expires_on,
                "auto_renew": subscription.auto_renew,
                "renewal_url": subscription.renewal_url,
                "price": subscription.price,
                "currency": subscription.currency,
                "covers": covers,
                "billing": graph.billing(subscription),
            })
        })
        .collect();
    let paths = graph.paths();
    let certificates: Vec<Value> = graph
        .certificates
        .iter()
        .filter(|certificate| certificate.lifecycle != Lifecycle::Decommissioned)
        .map(|certificate| (certificate, graph.certificate_expiry(certificate, &paths)))
        .filter(|(_, expiry)| expiry.watched_by.is_none())
        .map(|(certificate, expiry)| {
            json!({
                "id": certificate.id,
                "hostnames": certificate.hostnames,
                "issuer": certificate.issuer,
                "auto_renew": certificate.auto_renew,
                "expiry": expiry,
            })
        })
        .collect();
    let rest = graph.cost_without_project();
    let has_rest = !rest.monthly.is_empty() || !rest.unpriced.is_empty();
    let costs: Vec<Value> = graph
        .projects
        .iter()
        .map(|project| json!({ "project_id": project.id, "cost": graph.project_cost(project.id) }))
        .chain(has_rest.then(|| json!({ "project_id": null, "cost": rest })))
        .collect();

    Ok(inertia::render(
        "Renewals/Index",
        props! { subscriptions, certificates, costs, "directory" => graph.directory() },
    ))
}
