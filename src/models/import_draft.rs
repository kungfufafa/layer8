use std::collections::BTreeSet;

use laravel::crypt;
use laravel::model::{create, model, update};
use laravel::time::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use crate::models::{EntityType, User};

/// How long a file that was read waits to be saved, for nobody but whoever read it.
const KEPT_HOURS: i64 = 24;

/// A file that someone read to import, kept until they save it or leave it.
#[model]
pub struct ImportDraft {
    pub id: u64,
    pub user_id: u64,
    pub file_name: String,
    /// The `Sheet`, encrypted with the app key, because a file can hold anything.
    #[serde(skip)]
    pub sheet: String,
    pub created_at: Timestamp,
}

/// What a file holds for one kind of item, and what its reader chose of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sheet {
    pub kind: EntityType,
    /// The domain of a zone file, whose records are saved here without changing DNS anywhere.
    pub origin: Option<String>,
    pub columns: Vec<SheetColumn>,
    pub rows: Vec<SheetRow>,
    /// The lines that the reader leaves out.
    #[serde(default)]
    pub left_out: BTreeSet<usize>,
}

/// A column of the file, and the field of the form that it fills, if any.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SheetColumn {
    pub header: String,
    pub field: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SheetRow {
    /// Where the row begins in the file.
    pub line: usize,
    pub cells: Vec<String>,
}

impl ImportDraft {
    pub async fn keep(user: &User, file_name: &str, sheet: &Sheet) -> laravel::Result<Self> {
        create!(Self {
            user_id: user.id,
            file_name,
            sheet: crypt::encrypt(sheet)?,
            created_at: laravel::now().timestamp(),
        })
        .await
    }

    /// The draft of this person, which answers like one that doesn't exist to anyone else and once it's
    /// a day old.
    pub async fn of(user: &User, id: u64) -> laravel::Result<Self> {
        Self::query()
            .filter(Self::id.eq(id))
            .filter(Self::user_id.eq(user.id))
            .filter(Self::created_at.gt(kept_since()))
            .first()
            .await?
            .ok_or_else(|| laravel::abort(404))
    }

    pub fn contents(&self) -> laravel::Result<Sheet> {
        crypt::decrypt(&self.sheet)
    }

    pub async fn change(&mut self, sheet: &Sheet) -> laravel::Result<()> {
        update!(self {
            sheet: crypt::encrypt(sheet)?
        })
        .await?;

        Ok(())
    }

    /// Takes the draft for a save. A second save at the same time waits for the first, and then finds the
    /// draft gone, or back when the first one kept nothing.
    pub async fn take(&self) -> laravel::Result<()> {
        if Self::query().filter(Self::id.eq(self.id)).delete().await? == 0 {
            return Err(laravel::abort(404));
        }

        Ok(())
    }

    pub async fn forget_old() -> laravel::Result<()> {
        Self::query().filter(Self::created_at.le(kept_since())).delete().await?;

        Ok(())
    }
}

fn kept_since() -> Timestamp {
    (laravel::now() - KEPT_HOURS.hours()).timestamp()
}
