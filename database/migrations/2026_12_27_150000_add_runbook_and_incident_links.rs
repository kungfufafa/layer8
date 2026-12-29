use laravel::db::Transaction;
use laravel::db::schema::Blueprint;

const TABLES: [&str; 7] = [
    "domains",
    "subdomains",
    "compute_nodes",
    "apps",
    "workloads",
    "data_stores",
    "hops",
];

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB commit each DDL statement, so check before adding each column.
    for table in TABLES {
        add_column(tx, table, "runbook_url", |table| {
            table.text("runbook_url").nullable();
        })
        .await?;
        add_column(tx, table, "incident_url", |table| {
            table.text("incident_url").nullable();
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
