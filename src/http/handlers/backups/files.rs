use laravel::http::Download;
use laravel::prelude::*;
use laravel::stream::try_stream;

use crate::actions::{Side, kept_at};
use crate::models::{Backup, BackupCopy};

#[laravel::query]
pub struct Origin {
    /// The storage of the second copy, when the first can't be reached.
    #[default]
    side: Side,
}

/// Downloads one of the files of a backup from wherever it's kept, decrypted.
pub async fn show(
    backup: Backup,
    Params((_, file)): Params<(u64, usize)>,
    Query(origin): Query<Origin>,
) -> laravel::Result<Download> {
    if origin.side == Side::Copy && BackupCopy::arrived_of(&backup).await?.is_none() {
        return Err(laravel::abort(404));
    }
    let storage = match kept_at(&backup, origin.side).await? {
        Ok((_, storage)) => storage,
        Err(failure) => return Err(laravel::Error::msg(failure)),
    };
    let Some(file) = backup.files.0.into_iter().nth(file) else {
        return Err(laravel::abort(404));
    };
    let (path, size) = (file.path().to_owned(), file.size());
    let name = path.rsplit('/').next().unwrap_or(&path).to_owned();

    let contents = try_stream! {
        let mut offset = 0;

        while offset < size {
            let piece = storage.read(&path, offset).await.map_err(laravel::Error::msg)?;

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
