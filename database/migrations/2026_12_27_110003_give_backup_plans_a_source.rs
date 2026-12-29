use laravel::db::{self, Transaction, col, values};
use serde_json::json;

/// A plan backs up either databases or files, and `source` says which and where in one value. Every plan before
/// backs up databases, so its engine and container move into its source. The column stays nullable because SQLite
/// would have to rebuild the table for that, which it can't while backups point at its rows. Every plan gets a
/// source here, and every new one from the model.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB commit every statement, so each step checks whether an earlier run already took it...
    if !tx.schema().has_column("backup_plans", "source").await? {
        tx.schema()
            .alter("backup_plans", |table| {
                table.jsonb("source").nullable();
            })
            .await?;
    }

    if tx.schema().has_column("backup_plans", "engine").await? {
        let plans: Vec<(u64, String, Option<String>)> = db::table("backup_plans")
            .select(["id", "engine", "container"])
            .filter(col("source").is_null())
            .get()
            .await?;

        for (id, engine, container) in plans {
            let source = json!({ "kind": "database", "engine": engine, "container": container });

            db::table("backup_plans")
                .filter(col("id").eq(id))
                .update(values! { source: source })
                .await?;
        }

        tx.schema()
            .alter("backup_plans", |table| {
                table.drop_column(["engine", "container"]);
            })
            .await?;
    }

    let kinds = [
        ("data_store", "files", "Folder server"),
        ("data_store", "docker_volume", "Volume Docker"),
    ];

    db::table("graph_kinds")
        .insert_or_ignore(kinds.map(|(category, kind, label)| values! { category: category, kind: kind, label: label }))
        .await?;

    Ok(())
}
