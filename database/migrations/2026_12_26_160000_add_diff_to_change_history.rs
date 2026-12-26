use laravel::db::{Driver, Transaction};
use laravel::db::schema::Blueprint;

const TABLE: &str = "change_history";

// MySQL and MariaDB commit every statement, so each step checks whether an earlier run already took it...
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    add_column(tx, "diff", |table| {
        table.jsonb("diff").nullable();
    })
    .await?;
    add_column(tx, "secret_diff", |table| {
        table.text("secret_diff").nullable();
    })
    .await?;
    add_column(tx, "subject_type", |table| {
        table.string("subject_type").length(50).nullable();
    })
    .await?;
    add_column(tx, "subject_id", |table| {
        table.big_integer("subject_id").nullable();
    })
    .await?;
    add_column(tx, "subject_name", |table| {
        table.text("subject_name").default("");
    })
    .await?;
    add_column(tx, "source", |table| {
        table.string("source").nullable();
    })
    .await?;

    tx.schema()
        .alter(TABLE, |table| {
            table.enumeration("entity_type", ENTITY_TYPES).nullable().change();
            table.enumeration("action", ACTIONS).change();
            // A text column can't be indexed on MySQL and MariaDB, and a name is never that long...
            table.string("changed_by").default("").change();
        })
        .await?;

    for columns in [
        &["entity_type", "id"][..],
        &["action", "id"],
        &["changed_by", "id"],
        &["subject_type", "subject_id"],
        &["changed_at"],
        // Every page reads when each item was changed and checked last, so these cover those reads...
        &["entity_type", "entity_id", "action", "changed_at"],
        &["action", "subject_type", "entity_type", "entity_id"],
    ] {
        add_index(tx, columns).await?;
    }

    // SQLite compares times as text, and the column default wrote them unlike the app binds them, so a
    // date filter would misplace the old ones...
    if tx.driver() == Driver::Sqlite {
        tx.query(
            "UPDATE change_history SET changed_at = replace(changed_at, ' ', 'T') || '+00:00'
             WHERE changed_at LIKE '____-__-__ __:__:__'",
        )
        .statement()
        .await?;
    }

    Ok(())
}

async fn add_column(tx: &mut Transaction<'_>, column: &str, define: impl FnOnce(&mut Blueprint)) -> laravel::Result<()> {
    if !tx.schema().has_column(TABLE, column).await? {
        tx.schema().alter(TABLE, define).await?;
    }

    Ok(())
}

async fn add_index(tx: &mut Transaction<'_>, columns: &[&str]) -> laravel::Result<()> {
    let columns: Vec<String> = columns.iter().map(|column| (*column).to_owned()).collect();

    if !tx.schema().has_index(TABLE, columns.clone()).await? {
        tx.schema()
            .alter(TABLE, |table| {
                table.index(columns);
            })
            .await?;
    }

    Ok(())
}

const ENTITY_TYPES: [&str; 24] = [
    "domain",
    "subdomain",
    "dns_record",
    "ip",
    "network",
    "hop",
    "hop_listener",
    "hop_rule",
    "certificate",
    "compute_node",
    "app",
    "deployment",
    "workload",
    "data_store",
    "data_resource",
    "external_service",
    "policy",
    "provider",
    "subscription",
    "client",
    "project",
    "environment",
    "team",
    "person",
];

const ACTIONS: [&str; 13] = [
    "create",
    "update",
    "publish",
    "delete",
    "restore",
    "assign_project",
    "apply_template",
    "revert",
    "verify",
    "grant",
    "revoke",
    "upload",
    "copy",
];
