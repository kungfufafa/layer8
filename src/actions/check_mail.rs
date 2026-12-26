use std::collections::{BTreeSet, HashMap};

use laravel::model::row;
use laravel::task;

use crate::models::{Domain, Lifecycle, MailCheck};
use crate::sources::{self, DnsError, MailRecords, MailServer};

/// Looks up where the email of every domain in use goes. Returns how many couldn't be looked up, which
/// keep what was found before.
pub async fn check_mail() -> laravel::Result<usize> {
    let domains = Domain::query()
        .filter(Domain::lifecycle.ne(Lifecycle::Decommissioned))
        .order_by(Domain::id)
        .get()
        .await?;

    check_mail_of(domains).await
}

/// Looks up where the email of these domains goes.
pub async fn check_mail_of(domains: Vec<Domain>) -> laravel::Result<usize> {
    let count = domains.len();

    let found = task::map(domains, 8, async |domain: Domain| -> laravel::Result<_> {
        let records = sources::read_mail_records(&domain.name).await;

        Ok(records.inspect_err(log).ok().map(|records| (domain.id, records)))
    })
    .await?;
    let found: Vec<(u64, MailRecords)> = found.into_iter().flatten().collect();

    let hosts: BTreeSet<String> = found
        .iter()
        .flat_map(|(_, records)| &records.servers)
        .map(|server| server.host.clone())
        .collect();
    let servers = task::map(hosts, 20, async |host: String| -> laravel::Result<_> {
        Ok(sources::read_mail_server(&host).await.inspect_err(log).ok())
    })
    .await?;
    let servers: HashMap<&str, &MailServer> = servers
        .iter()
        .flatten()
        .map(|server| (server.host.as_str(), server))
        .collect();

    let now = laravel::now().timestamp();
    let checks: Vec<_> = found
        .into_iter()
        .filter_map(|(domain_id, mut records)| {
            for server in &mut records.servers {
                *server = (*servers.get(server.host.as_str())?).clone();
            }

            Some(row!(MailCheck {
                domain_id,
                records,
                checked_at: now,
            }))
        })
        .collect();
    let failures = count - checks.len();

    if !checks.is_empty() {
        MailCheck::upsert(
            checks,
            [MailCheck::domain_id],
            (MailCheck::records, MailCheck::checked_at),
        )
        .await?;
    }

    Ok(failures)
}

fn log(error: &DnsError) {
    tracing::warn!(%error, "the email of a domain couldn't be looked up");
}
