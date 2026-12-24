use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("workloads", |table| {
            table.integer("min_instances").nullable();
            table.integer("max_instances").nullable();
        })
        .await?;

    tx.schema()
        .alter("relations", |table| {
            table
                .enumeration(
                    "rel_type",
                    [
                        "runs_on",
                        "replica_of",
                        "binds_to",
                        "depends_on",
                        "assigned_to",
                        "owned_by",
                        "registered_at",
                        "dns_hosted_at",
                        "hosted_at",
                        "mail_at",
                        "covers",
                        "belongs_to_project",
                    ],
                )
                .change();
        })
        .await
}
