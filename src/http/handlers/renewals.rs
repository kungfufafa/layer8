use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::graph::Graph;
use crate::models::{CalendarFeed, Lifecycle, RelationType, Role, User};

pub async fn index(Authenticated(me): Authenticated<User>) -> laravel::Result<Page> {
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
        props! {
            subscriptions,
            certificates,
            costs,
            "calendar_feed" => CalendarFeed::query().filter(CalendarFeed::user_id.eq(me.id)).first().await?,
            "calendar_feeds" => calendar_feeds(&me).await?,
            "directory" => graph.directory(),
        },
    ))
}

/// Who has a calendar address, which only an admin sees, to take one back.
async fn calendar_feeds(me: &User) -> laravel::Result<Vec<Value>> {
    if me.role != Role::Admin {
        return Ok(Vec::new());
    }

    let feeds = CalendarFeed::query().order_by(CalendarFeed::created_at).get().await?;
    let users = User::query()
        .filter(User::id.is_in(feeds.iter().map(|feed| feed.user_id)))
        .get()
        .await?;

    Ok(feeds
        .iter()
        .filter_map(|feed| {
            let user = users.iter().find(|user| user.id == feed.user_id)?;

            Some(json!({
                "user_id": user.id,
                "name": user.name,
                "created_at": feed.created_at,
                "read_at": feed.read_at,
            }))
        })
        .collect())
}
