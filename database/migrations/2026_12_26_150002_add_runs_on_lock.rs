use laravel::db::{self, Transaction};

/// The row that everyone who adds a host waits on. Made here, because making it while relating takes a
/// shared lock first on MySQL and MariaDB, where two people relating at once then wait for each other.
pub async fn migrate(_: &mut Transaction<'_>) -> laravel::Result<()> {
    db::table("graph_settings")
        .insert_or_ignore(db::values! { key: "runs_on_lock", value: "" })
        .await?;

    Ok(())
}
