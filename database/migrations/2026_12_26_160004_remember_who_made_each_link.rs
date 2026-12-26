use laravel::db::Transaction;
use laravel::db::schema::Blueprint;

use crate::models::Relation;

/// A link that a sync made names its account or server, which can get a new name. It also keeps the
/// account or the server connection itself, starting with those that the names lead to now.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB commit every statement, so each step checks whether an earlier run already took it...
    for column in ["account_id", "connection_id"] {
        if !tx.schema().has_column("relations", column).await? {
            tx.schema()
                .alter("relations", |table: &mut Blueprint| {
                    table.big_integer(column).nullable();
                })
                .await?;
        }
    }

    Relation::find_makers_by_name().await
}
