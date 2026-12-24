use laravel::db::Transaction;

// These are the tables of `laravel::ai::tables!()`, which gives two indexes a name that is too long for
// MySQL and MariaDB...
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("agent_conversations", |table| {
            table.string("id").length(36).primary();
            table.string("participant_type");
            table.string("participant_id");
            table.string("title");
            table.long_text("meta").nullable();
            table.timestamp("created_at");
            table.timestamp("updated_at");

            table
                .index(["participant_type", "participant_id", "updated_at"])
                .name("agent_conversations_participant_index");
            table.index("updated_at");
        })
        .await?;

    tx.schema()
        .create("agent_conversation_messages", |table| {
            table.id();
            table.string("conversation_id").length(36);
            table.string("agent");
            table.string("role").length(32);
            table.string("status").length(32);
            table.long_text("content");
            table.long_text("payload");
            table.long_text("usage").nullable();
            table.long_text("meta").nullable();
            table.timestamp("created_at");

            table.index(["conversation_id", "id"]);
            table
                .index(["conversation_id", "status", "created_at"])
                .name("agent_conversation_messages_status_index");
        })
        .await
}
