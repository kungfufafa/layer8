use laravel::lang;
use laravel::model::{FoundOrCreated, create};

use crate::actions::relate;
use crate::models::{Change, ChangeAction, Domain, EntityKey, RelationType};
use crate::support::zones;

/// Finds or creates the registered domain that a hostname belongs to. One that is created belongs to
/// these projects, so that whoever only sees them keeps seeing it.
pub async fn parent_domain(hostname: &str, projects: &[EntityKey]) -> laravel::Result<Option<Domain>> {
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
        for &project in projects {
            relate(domain, RelationType::BelongsToProject, project).await?;
        }
    }

    Ok(Some(domain.into_model()))
}
