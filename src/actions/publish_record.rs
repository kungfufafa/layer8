use laravel::http::client;
use laravel::lang;
use laravel::model::update;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::graph::{DifferenceKind, Graph};
use crate::models::{Change, ChangeAction, DnsRecord, LinkedAccount, Source, Subdomain, SyncFailure};
use crate::sources::{self, ObservedRecord, PublishError, RECORD_TYPES, RecordChange, normalize_target};

/// What happened to a record in the inventory that should now happen at the provider too.
#[derive(Clone, Copy, Debug)]
pub enum RecordEdit<'a> {
    Added,
    Changed { from: &'a str },
    Removed,
}

/// Makes the provider that hosts the DNS of a record agree with the inventory. It takes effect for
/// visitors right away, so this belongs at the end of a transaction.
pub async fn publish_record(record: &DnsRecord, edit: RecordEdit<'_>) -> laravel::Result<Change> {
    let subdomain = Subdomain::find_or_fail(record.subdomain_id).await?;
    let name = format!("{} {}", subdomain.hostname, record.record_type);
    let accounts = LinkedAccount::query().order_by(LinkedAccount::id).get().await?;
    let host = LinkedAccount::dns_host_of(&subdomain.hostname, &accounts);

    let Some((zone, account)) = host.filter(|_| RECORD_TYPES.contains(&record.record_type.as_str())) else {
        invalid!(publish => lang::get!(":name can't be changed at a provider from here.", name = name));
    };
    let (zone, account) = (zone.to_owned(), account.clone());

    let siblings = DnsRecord::query()
        .filter(DnsRecord::subdomain_id.eq(record.subdomain_id) & DnsRecord::record_type.eq(&record.record_type))
        .get()
        .await?;
    let target = normalize_target(&record.target);
    let (before, after) = match edit {
        RecordEdit::Added => (None, Some(target)),
        RecordEdit::Changed { from } => (Some(normalize_target(from)), Some(target)),
        RecordEdit::Removed => (Some(target), None),
    };
    let change = RecordChange {
        zone,
        hostname: subdomain.hostname.to_lowercase(),
        record_type: record.record_type.clone(),
        before,
        after,
        proxied: record.proxied.filter(|_| account.source == Source::Cloudflare),
        recorded: siblings.iter().map(|record| normalize_target(&record.target)).collect(),
    };

    let Ok(access) = account.access() else {
        invalid!(publish => refused(&account.name));
    };

    if let Err(error) = sources::publish(&access, &change).await {
        tracing::warn!(account = account.name, %error, "a record couldn't be changed at a provider");
        invalid!(publish => explain(&error, &account.name, &name));
    }

    let source = account.name.clone();
    remember(account, &change).await?;

    let summary = if change.after.is_some() {
        lang::get!(":name was applied at :source.", name = name, source = source)
    } else {
        lang::get!(":name was removed from :source.", name = name, source = source)
    };

    Change::record_from(&source, record, ChangeAction::Publish, summary, Vec::new()).await
}

/// Settles a difference the other way around, by changing the provider instead of the inventory.
pub async fn publish_difference(key: &str) -> laravel::Result<Change> {
    let differences = Graph::load().await?.compare().differences;
    let difference = differences.iter().find(|difference| difference.key == key);

    if let Some(difference) = difference
        && let Some(entity) = difference.entity
        && let Some(record) = DnsRecord::find(entity.id).await?
    {
        match (difference.kind, difference.field, &difference.observed.value) {
            (DifferenceKind::Gone, ..) => return publish_record(&record, RecordEdit::Added).await,
            (DifferenceKind::Changed, Some("target"), Value::String(from)) => {
                return publish_record(&record, RecordEdit::Changed { from }).await;
            }
            (DifferenceKind::Changed, Some("proxied"), _) if record.proxied.is_some() => {
                let from = &record.target;
                return publish_record(&record, RecordEdit::Changed { from }).await;
            }
            _ => {}
        }
    }

    invalid!(publish => lang::get!("This difference can't be applied at the provider anymore."));
}

/// Updates what the provider reported last, so that the change isn't seen as a new difference.
async fn remember(mut account: LinkedAccount, change: &RecordChange) -> laravel::Result<()> {
    let mut observation = account.observation.clone();
    let records = observation
        .domains
        .iter_mut()
        .find(|domain| domain.name == change.zone)
        .and_then(|domain| domain.records.as_mut());

    if let Some(records) = records {
        let is_replaced = |record: &ObservedRecord| {
            record.hostname == change.hostname
                && record.record_type == change.record_type
                && (change.before.as_ref() == Some(&record.target) || change.after.as_ref() == Some(&record.target))
        };
        let proxied = records
            .iter()
            .find(|record| is_replaced(record))
            .and_then(|record| record.proxied);
        records.retain(|record| !is_replaced(record));
        records.extend(change.after.clone().map(|target| ObservedRecord {
            hostname: change.hostname.clone(),
            record_type: change.record_type.clone(),
            target,
            proxied: change.proxied.or(proxied),
        }));
    }

    update!(account { observation }).await
}

pub(super) fn refused(source: &str) -> String {
    lang::get!(":source doesn't let this token change DNS records.", source = source)
}

fn explain(error: &PublishError, source: &str, name: &str) -> String {
    match error {
        PublishError::Outdated(targets) => lang::get!(
            "At :source, :name now leads to :targets. Check again under Sync, and pick the right one.",
            source = source,
            name = name,
            targets = targets.join(", ")
        ),
        error => explain_failure(error, source),
    }
}

pub(super) fn explain_failure(error: &PublishError, source: &str) -> String {
    match error {
        PublishError::NoZone => lang::get!(":source doesn't have this domain anymore.", source = source),
        PublishError::Untrusted => lang::get!(
            ":source shows another certificate than before. Link it again under Sync if you trust it.",
            source = source
        ),
        PublishError::Outdated(_) => {
            lang::get!(
                ":source has something else by now. Check again under Sync.",
                source = source
            )
        }
        PublishError::Refused(reason) => {
            lang::get!(":source refused the change: :reason", source = source, reason = reason)
        }
        PublishError::Request(error) => match (SyncFailure::from(error), reason(error)) {
            (SyncFailure::Unauthorized, _) => refused(source),
            (SyncFailure::Unexpected, Some(reason)) => {
                lang::get!(":source refused the change: :reason", source = source, reason = reason)
            }
            _ => lang::get!(
                ":source couldn't be reached. Check again under Sync to see whether the change came through.",
                source = source
            ),
        },
    }
}

/// The provider's own explanation, if it gave one.
fn reason(error: &client::Error) -> Option<String> {
    let client::Error::Status(response) = error else {
        return None;
    };
    let body: Value = response.json().unwrap_or_else(|_| json!(null));

    [
        "/errors/0/message",
        "/errors/0/reason",
        "/error/message",
        "/message",
        "/error",
    ]
    .iter()
    .find_map(|path| body.pointer(path)?.as_str())
    .map(str::to_owned)
}
