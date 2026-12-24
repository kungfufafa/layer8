use laravel::db::Transaction;
use laravel::db::schema::Blueprint;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("environments", |table| {
            entity(table);
            table.string("name").unique();
            table.enumeration("class", ["prod", "nonprod"]);
        })
        .await?;

    tx.schema()
        .create("teams", |table| {
            entity(table);
            table.text("name");
        })
        .await?;

    tx.schema()
        .create("people", |table| {
            entity(table);
            table.text("name");
            table.boolean("active").default(true);
        })
        .await?;

    tx.schema()
        .create("provider_accounts", |table| {
            entity(table);
            table.text("name");
            table.text("category");
            table.text("kind").default("");
            table.text("kinds").default("");
            table.text("account_label").nullable();
            table.text("manage_url").nullable();
            table.text("ns_hint").nullable();
            table.text("access_how").nullable();
        })
        .await?;

    tx.schema()
        .create("clients", |table| {
            entity(table);
            table.text("name");
            table.text("contact_pic").nullable();
        })
        .await?;

    tx.schema()
        .create("projects", |table| {
            entity(table);
            table.foreign_id("client_id").constrained().cascade_on_delete();
            table.text("name");

            table.index("client_id");
        })
        .await?;

    tx.schema()
        .create("subscriptions", |table| {
            entity(table);
            table.foreign_id("provider_id").nullable().references("provider_accounts").null_on_delete();
            table.enumeration("service_kind", [
                "domain", "vps", "shared_hosting", "cloud_account", "cloud_resource", "dedicated", "colocation",
                "cdn", "email", "certificate", "license", "isp_link", "other",
            ]);
            table.text("plan_name").default("");
            table.text("provider_ref").nullable();
            table.date("starts_on").nullable();
            table.enumeration("billing_cycle", [
                "monthly", "quarterly", "yearly", "multi_year", "usage_based", "free", "one_time",
            ]).nullable();
            table.integer("cycle_months").nullable();
            table.decimal("price", 15, 2).nullable();
            table.text("currency").default("IDR");
            table.date("expires_on").nullable();
            table.boolean("auto_renew").nullable();
            table.text("renewal_url").nullable();
            table.text("payment_method").nullable();
            table.text("owner").nullable();

            table.index("provider_id");
        })
        .await?;

    Ok(())
}

fn entity(table: &mut Blueprint) {
    table.id();
    table.string("slug").unique();
    table
        .enumeration("lifecycle", ["planned", "active", "deprecated", "decommissioned"])
        .default("active");
    table.text("tags").default("");
    table.text("notes").default("");
    table.jsonb("attributes").default("{}");
}
