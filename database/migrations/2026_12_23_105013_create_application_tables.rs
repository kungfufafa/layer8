use laravel::db::Transaction;
use laravel::db::schema::Blueprint;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("apps", |table| {
            entity(table);
            table.text("service_name");
            table.text("service_version").nullable();
            table.integer("tier").nullable();
            table.text("framework_kind").nullable();
        })
        .await?;

    tx.schema()
        .create("deployments", |table| {
            entity(table);
            table.foreign_id("app_id").constrained().cascade_on_delete();
            table.foreign_id("environment_id").constrained();
            table.text("location").nullable();
            table.text("deployment_environment_name").nullable();

            table.index("environment_id");
        })
        .await?;

    tx.schema()
        .create("workloads", |table| {
            entity(table);
            table.foreign_id("deployment_id").constrained().cascade_on_delete();
            table.text("role").default("web");
            table.text("runtime_category").default("");
            table.text("runtime_kind").default("");
            table.text("listen_address").nullable();
            table.integer("listen_port").nullable();
            table.text("socket").nullable();
            table.integer("instance_count").nullable();

            table.index("deployment_id");
        })
        .await?;

    // A plain unique index lets two deployments without a location through, because NULLs differ...
    tx.query(
        "CREATE UNIQUE INDEX deployments_app_id_environment_id_location_unique
         ON deployments (app_id, environment_id, location) NULLS NOT DISTINCT",
    )
    .statement()
    .await?;

    Ok(())
}

fn entity(table: &mut Blueprint) {
    table.id();
    table.text("slug").unique();
    table
        .enumeration("lifecycle", ["planned", "active", "deprecated", "decommissioned"])
        .default("active");
    table.text("tags").default("");
    table.text("notes").default("");
    table.jsonb("attributes").default("{}");
}
