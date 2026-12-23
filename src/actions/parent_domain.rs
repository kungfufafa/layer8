use laravel::lang;
use laravel::model::{FoundOrCreated, create};

use crate::models::{Change, ChangeAction, Domain};
use crate::support::zones;

/// Finds or creates the registered domain that a hostname belongs to.
pub async fn parent_domain(hostname: &str) -> laravel::Result<Option<Domain>> {
    let Some(zone) = zones::registrable_domain(hostname) else {
        return Ok(None);
    };

    let domain = Domain::first_or_create(
        Domain::name.eq(zone),
        create!(Domain {
            notes: lang::get!("Zone derived from a hostname."),
            ..
        }),
    )
    .found_or_created()
    .await?;

    if let FoundOrCreated::Created(domain) = &domain {
        let summary = lang::get!(
            ":name was added from :hostname.",
            name = domain.name,
            hostname = hostname
        );
        Change::record(domain, ChangeAction::Create, summary).await?;
    }

    Ok(Some(domain.into_model()))
}
