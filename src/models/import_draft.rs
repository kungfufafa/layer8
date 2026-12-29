use std::collections::{BTreeMap, BTreeSet};

use laravel::model::{create, model, update};
use laravel::time::{Timestamp, ToSpan};
use laravel::{crypt, db, lang};
use serde::{Deserialize, Serialize};

use crate::models::{EntityType, User};

/// How long a file that was read waits to be saved, for nobody but whoever read it.
const KEPT_HOURS: i64 = 24;

/// How long one request may work on a draft before another may take over, should the first one die.
const WORKING_SECONDS: i64 = 60;

/// The lines of each draft that are saved, one row each, written in the transaction that saves the line.
const SAVED_ROWS: &str = "import_saved_rows";

/// A file that someone read to import, kept until they save it or leave it.
#[model]
pub struct ImportDraft {
    pub id: u64,
    pub user_id: u64,
    pub file_name: String,
    /// The `Sheet`, encrypted with the app key, because a file can hold anything.
    #[serde(skip)]
    pub sheet: String,
    /// Until when a request checks or saves its rows, so that two never do it at once.
    pub working_until: Option<Timestamp>,
    pub created_at: Timestamp,
}

/// What a file holds for one kind of item, what its reader chose of it, and what became of each row.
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
    /// Whether the reader asked to save the chosen rows, which goes on until none is left or they stop it.
    #[serde(default)]
    pub is_saving: bool,
}

/// A column of the file, and the field of the form that it fills, if any.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SheetColumn {
    pub header: String,
    pub field: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SheetRow {
    /// Where the row begins in the file.
    pub line: usize,
    pub cells: Vec<String>,
    /// What checking or saving the row found. A row has none until it's checked.
    #[serde(default)]
    pub result: Option<RowResult>,
}

/// What a row of a file does.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RowResult {
    #[serde(flatten)]
    pub outcome: Outcome,
    /// The item as the check found it, which a save must find the same.
    #[serde(default)]
    pub seen: String,
    /// What each link of the row pointed at when it was checked, which a save must point at too.
    #[serde(default)]
    pub links: BTreeMap<String, serde_json::Value>,
    /// What is added before the row, such as the subdomain of a record.
    #[serde(default)]
    pub adds: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    New,
    Changes {
        changes: Vec<CellChange>,
    },
    Same,
    /// Names an item that the row on this line adds, so it's checked when that one is saved.
    After {
        line: usize,
        is_new: bool,
    },
    Refused {
        reasons: Vec<Reason>,
    },
    /// What Layer8 doesn't keep, such as the SOA of a zone.
    Skipped {
        reason: String,
    },
    Saved,
}

/// A column that a row changes, in the words of the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellChange {
    pub column: String,
    pub from: String,
    pub to: String,
}

/// Why a row can't be saved, with the column at fault when there is one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reason {
    pub column: Option<String>,
    pub message: String,
}

impl RowResult {
    pub fn of(outcome: Outcome) -> Self {
        Self {
            outcome,
            seen: String::new(),
            links: BTreeMap::new(),
            adds: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

impl Sheet {
    /// Whether a save still has to do this row: one that is chosen, and that adds or changes something.
    pub fn is_due(&self, row: &SheetRow) -> bool {
        let outcome = row.result.as_ref().map(|result| &result.outcome);

        !self.left_out.contains(&row.line)
            && matches!(
                outcome,
                Some(Outcome::New | Outcome::Changes { .. } | Outcome::After { .. })
            )
    }

    pub fn saved(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| {
                row.result
                    .as_ref()
                    .is_some_and(|result| result.outcome == Outcome::Saved)
            })
            .count()
    }

    /// Marks the rows on these lines as saved, whatever the request that saved them could tell before it ended.
    fn mark_saved(&mut self, lines: &BTreeSet<usize>) {
        for row in &mut self.rows {
            if lines.contains(&row.line) {
                let result = row.result.take().unwrap_or_else(|| RowResult::of(Outcome::Saved));
                row.result = Some(RowResult {
                    outcome: Outcome::Saved,
                    ..result
                });
            }
        }
    }

    /// The chosen rows that aren't saved yet and still could be.
    pub fn unsaved(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| !self.left_out.contains(&row.line))
            .filter(|row| {
                !row.result.as_ref().is_some_and(|result| {
                    matches!(result.outcome, Outcome::Saved | Outcome::Same | Outcome::Skipped { .. })
                })
            })
            .count()
    }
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

    /// The drafts that this person hasn't finished, newest first.
    pub async fn open(user: &User) -> laravel::Result<Vec<Self>> {
        Self::query()
            .filter(Self::user_id.eq(user.id))
            .filter(Self::created_at.gt(kept_since()))
            .latest(Self::id)
            .get()
            .await
    }

    /// What the file holds and what became of each row, with every row that a save wrote down as saved.
    pub async fn contents(&self) -> laravel::Result<Sheet> {
        let mut sheet: Sheet = crypt::decrypt(&self.sheet)?;
        sheet.mark_saved(&self.saved_lines().await?);

        Ok(sheet)
    }

    /// Writes down that the row on this line is saved, in the transaction that saves it, so that no way of
    /// ending a request saves it twice. False when a save wrote it down before, which another request at
    /// work on the draft waits for.
    pub async fn note_saved(&self, line: usize) -> laravel::Result<bool> {
        let line = i64::try_from(line).map_err(|_| laravel::abort(422))?;
        let inserted = db::table(SAVED_ROWS)
            .insert_or_ignore(db::values! { import_draft_id: self.id, line: line })
            .await?;

        Ok(inserted > 0)
    }

    async fn saved_lines(&self) -> laravel::Result<BTreeSet<usize>> {
        let lines: Vec<i64> = db::table(SAVED_ROWS)
            .filter(db::col("import_draft_id").eq(self.id))
            .pluck("line")
            .await?;

        Ok(lines
            .into_iter()
            .filter_map(|line| usize::try_from(line).ok())
            .collect())
    }

    /// What the history calls the import, to tell what it saved.
    pub fn name(&self) -> String {
        lang::get!(
            "Import #:number: :file",
            number = self.id.to_string(),
            file = self.file_name.clone()
        )
    }

    /// Takes the draft for one request that checks or saves its rows, unless another one works on it.
    pub async fn take(&self) -> laravel::Result<bool> {
        let now = laravel::now();
        let until = (now.clone() + WORKING_SECONDS.seconds()).timestamp();
        let taken = update!(
            Self::query()
                .filter(Self::id.eq(self.id))
                .filter(Self::working_until.is_null() | Self::working_until.lt(now.timestamp())) {
                working_until: Some(until),
            }
        )
        .await?;

        Ok(taken == 1)
    }

    /// Changes the sheet as it is stored now, which another request may have changed in the meantime.
    pub async fn change(&self, apply: impl FnMut(&mut Sheet) + Send) -> laravel::Result<Sheet> {
        self.store(apply, false).await
    }

    /// Changes the sheet like `change`, and gives the draft back after `take`.
    pub async fn put_back(&self, apply: impl FnMut(&mut Sheet) + Send) -> laravel::Result<Sheet> {
        self.store(apply, true).await
    }

    async fn store(&self, mut apply: impl FnMut(&mut Sheet) + Send, is_put_back: bool) -> laravel::Result<Sheet> {
        let mut stored = None;

        db::transaction(async |_| {
            let draft = Self::query()
                .filter(Self::id.eq(self.id))
                .lock_for_update()
                .first()
                .await?
                .ok_or_else(|| laravel::abort(404))?;
            let mut sheet = draft.contents().await?;
            apply(&mut sheet);
            let working_until = if is_put_back { None } else { draft.working_until };
            update!(Self::query().filter(Self::id.eq(self.id)) {
                sheet: crypt::encrypt(&sheet)?,
                working_until,
            })
            .await?;
            stored = Some(sheet);

            Ok(())
        })
        .await?;

        stored.ok_or_else(|| laravel::abort(404))
    }

    /// Deletes the draft, and gives what it held with the rows saved until then. A row that a request saves
    /// at that moment holds the draft, so it's counted too.
    pub async fn put_away(&self) -> laravel::Result<Sheet> {
        let mut put_away = None;

        db::transaction(async |_| {
            let draft = Self::query()
                .filter(Self::id.eq(self.id))
                .lock_for_update()
                .first()
                .await?
                .ok_or_else(|| laravel::abort(404))?;
            put_away = Some(draft.contents().await?);
            Self::query().filter(Self::id.eq(self.id)).delete().await?;

            Ok(())
        })
        .await?;

        put_away.ok_or_else(|| laravel::abort(404))
    }

    pub async fn forget_old() -> laravel::Result<()> {
        Self::query().filter(Self::created_at.le(kept_since())).delete().await?;

        Ok(())
    }
}

fn kept_since() -> Timestamp {
    (laravel::now() - KEPT_HOURS.hours()).timestamp()
}
