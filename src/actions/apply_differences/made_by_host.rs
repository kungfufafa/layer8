use std::iter;

use laravel::lang;

use crate::actions::delete_entity;
use crate::graph::Graph;
use crate::models::{Change, DnsRecord, EntityKey, EntityType, Subdomain};

/// Removes what a provider made for its own programs from the inventory, where an earlier version of Layer8
/// put it. Only what Layer8 added by itself goes, while nothing else knows it and no person touched it since.
/// The history keeps it, so that it can be restored.
pub(super) async fn forget() -> laravel::Result<()> {
    let graph = Graph::load().await?;
    let leftovers: Vec<_> = graph
        .subdomains
        .iter()
        .filter_map(|subdomain| Some((subdomain, made_by_host(&graph, subdomain)?)))
        .collect();

    if leftovers.is_empty() {
        return Ok(());
    }

    let ids: Vec<u64> = leftovers
        .iter()
        .flat_map(|(subdomain, (records, _))| iter::once(subdomain.id).chain(records.iter().map(|record| record.id)))
        .collect();
    let history = Change::query()
        .filter(
            Change::entity_type.is_in([EntityType::Subdomain, EntityType::DnsRecord]) & Change::entity_id.is_in(ids),
        )
        .get()
        .await?;
    let is_untouched = |entity: EntityKey| {
        let label = graph.label(entity);
        // Rows from before the upgrade name their account only in their summary.
        let is_synced = |change: &&Change| {
            change.source.is_some()
                || graph.accounts.iter().any(|account| {
                    let source = &account.name;
                    change.summary == lang::get!(":name was added from :source.", name = label, source = source)
                        || change.summary
                            == lang::get!(":name was updated from :source.", name = label, source = source)
                })
        };
        let changes: Vec<&Change> = history
            .iter()
            .filter(|change| change.entity() == Some(entity))
            .collect();
        let is_unknown = graph
            .edges_to(entity)
            .all(|edge| edge.from.entity_type == EntityType::DnsRecord);

        !changes.is_empty() && changes.iter().all(is_synced) && is_unknown
    };

    for (subdomain, (records, is_all)) in leftovers {
        let entities = iter::once(subdomain.into()).chain(records.iter().map(|&record| record.into()));

        if !entities.into_iter().all(is_untouched) {
            continue;
        }

        // The name goes along with its last record...
        if is_all {
            delete_entity(subdomain, true).await?;
        } else {
            for record in records {
                delete_entity(record, true).await?;
            }
        }
    }

    Ok(())
}

/// The records of a name that the provider of its zone made for its own programs, and whether those are all
/// of them.
fn made_by_host<'a>(graph: &'a Graph, subdomain: &Subdomain) -> Option<(Vec<&'a DnsRecord>, bool)> {
    let account = graph
        .dns_host_of(&subdomain.hostname)
        .filter(|account| account.failure.is_none())?;
    let is_made = |record: &&DnsRecord| {
        account
            .observation
            .made_by_host
            .iter()
            .any(|made| made.hostname == subdomain.hostname && made.record_type == record.record_type)
    };
    let (made, others): (Vec<&DnsRecord>, Vec<&DnsRecord>) = graph
        .dns_records
        .iter()
        .filter(|record| record.subdomain_id == subdomain.id)
        .partition(is_made);

    (!made.is_empty()).then_some((made, others.is_empty()))
}
