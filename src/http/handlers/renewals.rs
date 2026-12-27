use laravel::inertia::{self, Page, props};
use serde::Serialize;
use serde_json::{Value, json};

use crate::graph::Graph;
use crate::models::{Lifecycle, RelationType};

pub async fn index() -> laravel::Result<Page> {
    let graph = Graph::visible().await?;
    let Renewals {
        subscriptions,
        certificates,
        costs,
    } = Renewals::of(&graph);

    Ok(inertia::render(
        "Renewals/Index",
        props! { subscriptions, certificates, costs, "directory" => graph.directory() },
    ))
}

/// What runs out and what it costs, for the page and for scripts.
#[derive(Serialize)]
pub struct Renewals {
    pub subscriptions: Vec<Value>,
    pub certificates: Vec<Value>,
    pub costs: Vec<Value>,
}

impl Renewals {
    pub fn of(graph: &Graph) -> Self {
        let subscriptions = graph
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
        let certificates = graph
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
        let costs = graph
            .projects
            .iter()
            .map(|project| json!({ "project_id": project.id, "cost": graph.project_cost(project.id) }))
            .chain(has_rest.then(|| json!({ "project_id": null, "cost": rest })))
            .collect();

        Self {
            subscriptions,
            certificates,
            costs,
        }
    }
}
