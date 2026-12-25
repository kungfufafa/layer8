use std::collections::BTreeSet;

use laravel::task;
use serde::Deserialize;

use super::{CONCURRENCY, Panel, Routing, is_temporary, observation_of, observe_domain};
use crate::sources::{Access, Observation, ObserveError, clean};

/// A domain on the server, whichever account it's in.
#[derive(Deserialize)]
struct Domain {
    domain: String,
    #[serde(rename = "domain_type")]
    role: String,
    user: String,
}

#[derive(Deserialize)]
struct Domains {
    #[serde(default)]
    domains: Vec<Domain>,
}

/// Reads all accounts on a server. It says nothing about the server itself, because the provider that it's
/// rented from knows more about that.
pub async fn observe(access: &Access) -> Result<Observation, ObserveError> {
    let panel = Panel::reading(access);
    let answer: Domains = panel.ask_server("get_domain_info", &[]).await?;
    // A subdomain is in the DNS of the domain above it...
    let found: Vec<Domain> = answer
        .domains
        .into_iter()
        .filter(|domain| domain.role != "sub" && !is_temporary(&clean(&domain.domain)))
        .collect();

    if found.is_empty() {
        return Err(ObserveError::NothingVisible);
    }

    let users: BTreeSet<String> = found.iter().map(|domain| domain.user.clone()).collect();
    let mail_routings = task::map(users.clone(), CONCURRENCY, async |user: String| {
        let routings: Result<Vec<Routing>, ObserveError> = panel.ask_account(&user, "Email", "list_mxs", &[]).await;

        Ok::<_, ObserveError>(
            routings
                .inspect_err(
                    |error| tracing::warn!(%error, user, "the email routing of a cPanel account couldn't be read"),
                )
                .unwrap_or_default(),
        )
    })
    .await?;

    let addons_of = |user: &str| -> BTreeSet<String> {
        found
            .iter()
            .filter(|domain| domain.user == user && domain.role != "main")
            .map(|domain| clean(&domain.domain))
            .collect()
    };
    let names: Vec<(String, BTreeSet<String>)> = found
        .iter()
        .map(|domain| (clean(&domain.domain), addons_of(&domain.user)))
        .collect();
    let domains = task::map(names, CONCURRENCY, async |(name, addons)| {
        observe_domain(&panel, name, &addons).await
    })
    .await?;

    Ok(Observation {
        mail_routings: mail_routings.iter().flatten().map(Routing::observed).collect(),
        ..observation_of(domains)
    })
}
