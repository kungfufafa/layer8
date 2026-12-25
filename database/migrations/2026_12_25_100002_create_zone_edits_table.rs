use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("zone_edits", |table| {
            table.id();
            table.foreign_id("domain_id").constrained().cascade_on_delete();
            table.jsonb("removed").default("[]");
            table.jsonb("added").default("[]");
            table
                .foreign_id("mail_account_id")
                .nullable()
                .references("linked_accounts")
                .null_on_delete();
            table.boolean("is_mail_local").default(false);
            table.string("changed_by").default("");
            table.timestamp_tz("changed_at");
            table.timestamp_tz("undone_at").nullable();
        })
        .await
}
