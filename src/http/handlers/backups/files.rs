use laravel::http::Download;
use laravel::prelude::*;
use laravel::stream::try_stream;

use crate::models::{Backup, BackupDestination};
use crate::support::rclone::Storage;

/// Downloads one of the files of a backup from wherever it's kept.
pub async fn show(backup: Backup, Params((_, file)): Params<(u64, usize)>) -> laravel::Result<Download> {
    let Some(file) = backup.files.0.into_iter().nth(file) else {
        return Err(laravel::abort(404));
    };
    let destination = BackupDestination::find_or_fail(backup.backup_destination_id).await?;
    let storage = Storage::open(&destination.decrypted()?, &destination.folder)?;
    let name = file.path.rsplit('/').next().unwrap_or(&file.path).to_owned();

    let contents = try_stream! {
        let mut offset = 0;

        while offset < file.size {
            let piece = storage.read(&file.path, offset).await.map_err(laravel::Error::msg)?;

            // A download that was cut short has to look like one...
            if piece.is_empty() {
                Err(laravel::Error::msg("the backup is shorter than it was"))?;
            }

            offset += piece.len() as u64;
            yield piece;
        }
    };

    Ok(Download::try_stream::<_, _, laravel::Error>(name, contents))
}
