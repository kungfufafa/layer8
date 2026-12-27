use laravel::prelude::*;
use serde_json::{Value, json};

use crate::graph::{ExpiryBucket, Graph};
use crate::http::handlers::api::{self, Params};
use crate::models::{EntityKey, EntityType, Lifecycle, RelationType};

/// What runs out, and what it costs in a month, as Segera habis tells it.
pub async fn index(request: Request) -> laravel::Result<Json<Value>> {
    let params = Params::of(&request, &["client"])?;
    let graph = api::graph(params.get("client")).await?;
    let at = |key: EntityKey| api::pointer(&graph, key);

    let subscriptions: Vec<Value> = graph
        .running_subscriptions()
        .map(|subscription| {
            let billing = graph.billing(subscription);
            let runs_out = billing.bucket != ExpiryBucket::NotApplicable;

            json!({
                "item": at(subscription.into()),
                "provider": subscription.provider_id.map_or(Value::Null, |id| at(EntityType::Provider.key(id))),
                "expires_on": subscription.expires_on.filter(|_| runs_out),
                "days_left": billing.days_left.filter(|_| runs_out),
                "auto_renew": subscription.auto_renew,
                "renewal_url": subscription.renewal_url,
                "price": subscription.price.as_ref().map(|price| api::money(price, &subscription.currency)),
                "monthly": billing.monthly.as_ref().map(|monthly| api::money(monthly, &subscription.currency)),
                "covers": seen(&graph, graph.related(subscription, RelationType::Covers)),
            })
        })
        .collect();

    let paths = graph.paths();
    let certificates: Vec<Value> = graph
        .certificates
        .iter()
        .filter(|certificate| certificate.lifecycle != Lifecycle::Decommissioned)
        .map(|certificate| {
            let expiry = graph.certificate_expiry(certificate, &paths);

            json!({
                "item": at(certificate.into()),
                "hostnames": api::list(&certificate.hostnames),
                "issuer": certificate.issuer,
                "auto_renew": certificate.auto_renew,
                "expires_on": expiry.expires_on,
                "days_left": expiry.days_left,
                "read_from": expiry.watched_by.map_or(Value::Null, at),
            })
        })
        .collect();

    let rest = graph.cost_without_project();
    let has_rest = !rest.monthly.is_empty() || !rest.unpriced.is_empty();
    let costs: Vec<Value> = graph
        .projects
        .iter()
        .map(|project| (at(project.into()), graph.project_cost(project.id)))
        .chain(has_rest.then_some((Value::Null, rest)))
        .map(|(project, cost)| {
            let unpriced = cost.unpriced.iter().map(|id| EntityType::Subscription.key(*id));

            json!({
                "project": project,
                "monthly": cost.monthly.iter().map(|(currency, amount)| api::money(amount, currency)).collect::<Vec<_>>(),
                "unpriced": seen(&graph, unpriced),
            })
        })
        .collect();

    Ok(Json(json!({
        "subscriptions": subscriptions,
        "certificates": certificates,
        "costs": costs,
    })))
}

fn seen(graph: &Graph, keys: impl Iterator<Item = EntityKey>) -> Vec<Value> {
    keys.map(|key| api::pointer(graph, key))
        .filter(|item| !item.is_null())
        .collect()
}
