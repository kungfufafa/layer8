use std::collections::BTreeMap;

use laravel::db::{self, Transaction, values};
use serde_json::Value;

/// The files of a backup stay at their storage when their plan, server, or store is removed, and their rows go
/// with it. Layer8 remembers the folder of each backup and of its second copy from now on, starting with those
/// that it knows of.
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
    let backups: Vec<(u64, u64, Value)> = if tx.schema().has_table("backups").await? {
        db::table("backups")
            .select(["id", "backup_destination_id", "files"])
            .get()
            .await?
    } else {
        Vec::new()
    };
    let own: Vec<(u64, u64, Option<String>)> = if tx.schema().has_table("self_backups").await? {
        db::table("self_backups")
            .select(["id", "backup_destination_id", "path"])
            .get()
            .await?
    } else {
        Vec::new()
    };
    let copies: Vec<(u64, Option<u64>, Option<u64>)> = if tx.schema().has_table("backup_copies").await? {
        db::table("backup_copies")
            .select(["backup_destination_id", "backup_id", "self_backup_id"])
            .get()
            .await?
    } else {
        Vec::new()
    };
    // The storage and the paths of each backup, by its id...
    let backups: BTreeMap<u64, (u64, Vec<String>)> = backups
        .into_iter()
        .map(|(id, storage, files)| {
            let paths = files
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|file| Some(file["path"].as_str()?.to_owned()))
                .collect();

            (id, (storage, paths))
        })
        .collect();
    let own: BTreeMap<u64, (u64, Vec<String>)> = own
        .into_iter()
        .map(|(id, storage, path)| (id, (storage, path.into_iter().collect())))
        .collect();
    // A second copy lies at the same paths as its backup, at another storage...
    let copied = copies.into_iter().filter_map(|(storage, backup, own_backup)| {
        let (_, paths) = backup
            .and_then(|id| backups.get(&id))
            .or_else(|| own_backup.and_then(|id| own.get(&id)))?;

        Some((storage, paths))
    });
    let kept = backups.values().chain(own.values()).map(|(storage, paths)| (*storage, paths));

    for (storage, paths) in kept.chain(copied) {
        for folder in paths.iter().filter_map(|path| path.split('/').next()) {
            if !folder.is_empty() {
                db::table("backup_places")
                    .insert_or_ignore(values! { backup_destination_id: storage, path: folder })
                    .await?;
            }
        }
    }

    Ok(())
}
