use laravel::db::{self, Transaction};

/// Nothing was ever checked before today, so the age of what was recorded counts from here.
pub async fn migrate(_tx: &mut Transaction<'_>) -> laravel::Result<()> {
    db::table("graph_settings")
        .insert_or_ignore(db::values! {
            key: "verification_started_on",
            value: laravel::now().date().to_string(),
        })
        .await?;

    Ok(())
}
