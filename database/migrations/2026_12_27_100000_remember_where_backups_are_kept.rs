use laravel::db::{self, Transaction, values};
use serde_json::Value;

/// The files of a backup stay at their storage when their plan, server, or store is removed, and their rows go
/// with it. Layer8 remembers the folder of each backup from now on, starting with those that it knows of.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep what a failed run made, which may lack its indexes...
    tx.schema().drop_if_exists("backup_places").await?;

    tx.schema()
        .create("backup_places", |table| {
            table.id();
            table.foreign_id("backup_destination_id").constrained().cascade_on_delete();
            table.string("path");

            table.unique(["backup_destination_id", "path"]);
        })
        .await?;

    // A table that a group of migrations merged later makes is still empty when it comes...
    let backups: Vec<(u64, Value)> = if tx.schema().has_table("backups").await? {
        db::table("backups").select(["backup_destination_id", "files"]).get().await?
    } else {
        Vec::new()
    };
    let own: Vec<(u64, Option<String>)> = if tx.schema().has_table("self_backups").await? {
        db::table("self_backups").select(["backup_destination_id", "path"]).get().await?
    } else {
        Vec::new()
    };
    let files = backups.into_iter().flat_map(|(storage, files)| {
        let paths: Vec<String> = files
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|file| Some(file["path"].as_str()?.to_owned()))
            .collect();

        paths.into_iter().map(move |path| (storage, path))
    });
    let own = own.into_iter().filter_map(|(storage, path)| Some((storage, path?)));

    for (storage, path) in files.chain(own) {
        if let Some(folder) = path.split('/').next().filter(|folder| !folder.is_empty()) {
            db::table("backup_places")
                .insert_or_ignore(values! { backup_destination_id: storage, path: folder })
                .await?;
        }
    }

    Ok(())
}
