use laravel::model::row;
use laravel::task;

use crate::models::{DeadEnds, Domain, Lifecycle, LinkedAccount, ZoneCheck, ZoneRecords};
use crate::sources::{self, ZoneRecord};

/// Reads everything that the DNS of every domain in use says. Returns how many couldn't be read, which
/// keep what was found before.
pub async fn check_zones() -> laravel::Result<usize> {
    let domains = Domain::query()
        .filter(Domain::lifecycle.ne(Lifecycle::Decommissioned))
        .order_by(Domain::id)
        .get()
        .await?;

    check(domains).await
}

/// Reads the domains again whose DNS an account hosts, which can show more than everyone else sees.
pub async fn check_zones_at(account: &LinkedAccount) -> laravel::Result<usize> {
    let names: Vec<_> = account
        .observation
        .domains
        .iter()
        .filter(|domain| domain.records.is_some())
        .map(|domain| domain.name.clone())
        .collect();

    check(Domain::query().filter(Domain::name.is_in(names)).get().await?).await
}

async fn check(domains: Vec<Domain>) -> laravel::Result<usize> {
    let hosts = LinkedAccount::dns_hosts().await?;
    let count = domains.len();
    let now = laravel::now().timestamp();

    let checks = task::map(domains, 4, async |domain: Domain| -> laravel::Result<_> {
        let account = hosts.get(&domain.name);
        let Some(records) = read(&domain.name, account).await else {
            return Ok(None);
        };
        let dead_ends = DeadEnds(sources::find_dead_ends(&domain.name, &records).await);

        Ok(Some(row!(ZoneCheck {
            domain_id: domain.id,
            linked_account_id: account.map(|account| account.id),
            records: ZoneRecords(records),
            dead_ends,
            checked_at: now,
        })))
    })
    .await?;
    let checks: Vec<_> = checks.into_iter().flatten().collect();
    let failures = count - checks.len();

    if !checks.is_empty() {
        ZoneCheck::upsert(
            checks,
            [ZoneCheck::domain_id],
            (
                ZoneCheck::linked_account_id,
                ZoneCheck::records,
                ZoneCheck::dead_ends,
                ZoneCheck::checked_at,
            ),
        )
        .await?;
    }

    Ok(failures)
}

async fn read(domain: &str, account: Option<&LinkedAccount>) -> Option<Vec<ZoneRecord>> {
    let Some(account) = account else {
        return sources::read_public_zone(domain)
            .await
            .inspect_err(|error| tracing::warn!(%error, "the DNS of a domain couldn't be looked up"))
            .ok();
    };

    sources::read_zone(&account.access().ok()?, domain)
        .await
        .inspect_err(|error| tracing::warn!(account = account.name, %error, "the DNS of a domain couldn't be read"))
        .ok()
}
