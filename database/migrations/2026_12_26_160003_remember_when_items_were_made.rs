use laravel::db::Transaction;
use laravel::db::schema::Blueprint;

/// The table of every kind of item as of this migration, and the table of the links between them.
const TABLES: [&str; 25] = [
    "domains",
    "subdomains",
    "dns_records",
    "ips",
    "networks",
    "hops",
    "hop_listeners",
    "hop_rules",
    "certificates",
    "compute_nodes",
    "apps",
    "deployments",
    "workloads",
    "data_stores",
    "data_resources",
    "external_services",
    "policies",
    "provider_accounts",
    "subscriptions",
    "clients",
    "projects",
    "environments",
    "teams",
    "people",
    "relations",
];

/// What a form or a sync makes along the way has no history row of its own, so every kind and every
/// link keeps when it was made. What was made before stays without.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB commit every statement, so each step checks whether an earlier run already took it...
    for table in TABLES {
        add_column(tx, table, "created_at", |table| {
            table.timestamp_tz("created_at").nullable();
        })
        .await?;
    }

    Ok(())
}

async fn add_column(
    tx: &mut Transaction<'_>,
    table: &str,
    column: &str,
    define: impl FnOnce(&mut Blueprint),
) -> laravel::Result<()> {
    if !tx.schema().has_column(table, column).await? {
        tx.schema().alter(table, define).await?;
    }

    Ok(())
}
