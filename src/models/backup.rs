use laravel::model::{create, model, update};
use laravel::prelude::*;
use laravel::time::{Timestamp, ZonedDateTime};
use laravel::{crypt, db, lang};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::Clearance;
use crate::sources::Place;
use crate::support::rclone::{Storage, Usage};

/// How long after a failure a backup is tried again, unless the next one is due sooner.
const RETRY_AFTER_HOURS: i64 = 1;

/// How long after its moment a backup should have started, which a scheduler does within a minute.
const START_WITHIN_HOURS: i64 = 1;

/// How long a backup may take before its job is stopped.
pub const BACKUP_TIMEOUT_HOURS: i64 = 12;

/// So many of the newest backups that succeeded stay whatever their age, at each storage that keeps them, so
/// that a run of failures never leaves none.
pub const KEPT_AT_LEAST: usize = 3;

/// A place that `rclone` can keep backups at.
#[model]
pub struct BackupDestination {
    pub id: u64,
    pub name: String,
    pub kind: DestinationKind,
    #[default]
    pub access: Access,
    /// What may be shown of the settings in `config`.
    #[default]
    pub settings: Value,
    /// Settings for `rclone`. Encrypted, and only decrypted when they're used.
    #[serde(skip)]
    pub config: String,
    #[default]
    pub folder: String,
    /// When it was last checked, or `None` while it waits for someone to log in there.
    pub checked_at: Option<Timestamp>,
    /// Why the latest check or login failed.
    pub failure: Option<String>,
    /// When the checks that fail one after another began to.
    pub failing_since: Option<Timestamp>,
    /// What the place told about its space the last time it worked, or `None` for what it doesn't tell.
    pub used_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    /// When the space above was read, which can be before the latest check.
    pub usage_read_at: Option<Timestamp>,
    /// What new backups are encrypted with there, or `None` while they're kept as they are.
    pub encryption_key_id: Option<u64>,
}

/// What Layer8 may do at a place besides keeping backups. Only Google Drive also holds it to that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    #[default]
    BackupsOnly,
    /// Anything that is kept there may be looked through.
    AllFiles,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum DestinationKind {
    Drive,
    Onedrive,
    S3,
    Sftp,
    Ftp,
    /// Anything else that `rclone` knows, with settings in its own format.
    Other,
}

impl DestinationKind {
    /// Whether someone logs in there through the browser, which is also how its access is changed.
    pub fn needs_login(self) -> bool {
        matches!(self, Self::Drive | Self::Onedrive)
    }
}

/// What is backed up on a server, and when it happens.
#[model]
pub struct BackupPlan {
    pub id: u64,
    pub data_store_id: u64,
    /// The server that what is backed up is read through.
    pub compute_node_id: u64,
    pub backup_destination_id: u64,
    /// Where every backup that succeeded is copied to besides.
    pub copy_destination_id: Option<u64>,
    pub source: BackupSource,
    pub frequency: Frequency,
    /// The hour of the day in `timezone`.
    pub hour: i8,
    pub timezone: String,
    pub keep_days: i64,
    #[default]
    pub tests_restores: bool,
}

/// What a plan backs up, which is always exactly one of these.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, db::Json)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BackupSource {
    /// Every database of one engine, on the server itself or in one of its containers.
    Database(Place),
    /// Folders and files by their absolute paths, without what matches a pattern to leave out.
    Paths { paths: Vec<String>, leave_out: Vec<String> },
    /// One Docker volume, read where Docker keeps it.
    Volume { name: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    Postgres,
    /// MariaDB too, which speaks the same language.
    Mysql,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Frequency {
    Hourly,
    Daily,
    /// On Sundays.
    Weekly,
}

/// One time that every database of a plan was copied.
#[model]
pub struct Backup {
    pub id: u64,
    pub backup_plan_id: u64,
    pub backup_destination_id: u64,
    pub status: BackupStatus,
    #[default]
    pub files: BackupFiles,
    pub failure: Option<String>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    #[default]
    pub is_testing: bool,
    /// When its files were last restored into a temporary database.
    pub tested_at: Option<Timestamp>,
    pub test_failure: Option<String>,
    /// What its files are encrypted with, or `None` when they're kept as they are.
    pub encryption_key_id: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum BackupStatus {
    Running,
    Succeeded,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(transparent)]
pub struct BackupFiles(pub Vec<BackupFile>);

/// A file that a backup made, which every backup of databases has one of for each database, and every backup of
/// files has one of for all of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BackupFile {
    /// A database, copied by its engine.
    Dump {
        database: String,
        /// Where it's kept, inside the folder of the destination.
        path: String,
        size: u64,
    },
    /// Folders, files, or a volume, as one archive made with `tar` and compressed with `gzip`.
    Archive {
        path: String,
        size: u64,
        /// How many files, folders, and links it holds.
        entries: u64,
        /// Which files changed while they were read, which it may hold halfway.
        remark: Option<String>,
    },
}

impl BackupFile {
    pub fn path(&self) -> &str {
        match self {
            Self::Dump { path, .. } | Self::Archive { path, .. } => path,
        }
    }

    pub fn size(&self) -> u64 {
        match self {
            Self::Dump { size, .. } | Self::Archive { size, .. } => *size,
        }
    }
}

/// A folder of a storage that Layer8 kept backups in. Their files stay there when their plan, server, or store
/// is removed and their rows go with it, so Layer8 remembers where it put them.
#[model]
pub struct BackupPlace {
    pub id: u64,
    pub backup_destination_id: u64,
    /// Inside the folder of the destination.
    pub path: String,
}

impl BackupPlace {
    /// Remembers a folder, also when two backups that write there at once both do.
    pub async fn remember(backup_destination_id: u64, path: &str) -> laravel::Result<()> {
        db::table("backup_places")
            .insert_or_ignore(db::values! { backup_destination_id: backup_destination_id, path: path })
            .await?;

        Ok(())
    }
}

impl BackupDestination {
    pub fn decrypted(&self) -> laravel::Result<String> {
        crypt::decrypt_string(&self.config)
    }

    /// Whether people may look through everything that is kept there, rather than only Layer8's own folder. Only
    /// once the place has worked, which for Drive and OneDrive means once someone has logged in.
    pub fn may_browse(&self) -> bool {
        self.access == Access::AllFiles && self.checked_at.is_some()
    }

    /// Whether this person may look through everything that is kept there: an admin, or someone who was given
    /// the place to look at or to manage.
    pub fn may_be_browsed_by(&self, clearance: &Clearance) -> bool {
        self.may_browse() && clearance.may_view_storage(self.id)
    }

    /// Whether the server showed another key than the one that it had when it was first connected, which an
    /// admin may accept once they know why.
    pub fn has_new_host_key(&self) -> bool {
        let changed = lang::get!("The server identified itself differently than before.");

        self.kind == DestinationKind::Sftp
            && self
                .failure
                .as_deref()
                .is_some_and(|failure| failure.starts_with(&changed))
    }

    /// Writes down how a check went, with the settings as `rclone` left them, because it renews logins there.
    /// A check that couldn't read the space keeps what was read before, and when. Nothing is written when someone
    /// else changed the settings since they were loaded, such as with a new login, and then this returns `false`.
    pub async fn remember_check(
        &mut self,
        checked: Result<Option<Usage>, String>,
        config: &str,
    ) -> laravel::Result<bool> {
        let now = laravel::now().timestamp();
        let known = Usage {
            used: self.used_bytes,
            free: self.free_bytes,
            total: self.total_bytes,
        };
        let (failure, failing_since, usage, usage_read_at) = match checked {
            Ok(Some(usage)) => (None, None, usage, Some(now)),
            Ok(None) => (None, None, known, self.usage_read_at),
            Err(failure) => (
                Some(failure),
                Some(self.failing_since.unwrap_or(now)),
                known,
                self.usage_read_at,
            ),
        };
        let encrypted = self.encrypted(config)?;
        let written = update!(self.unchanged() {
            config: &encrypted,
            checked_at: now,
            failure: failure,
            failing_since: failing_since,
            used_bytes: usage.used,
            free_bytes: usage.free,
            total_bytes: usage.total,
            usage_read_at: usage_read_at,
        })
        .await?;

        if written == 0 {
            return Ok(false);
        }

        self.refresh().await?;

        Ok(true)
    }

    /// Keeps the settings as `rclone` left them, because it renews logins and remembers servers there. Settings
    /// that someone changed meanwhile are newer, and stay.
    pub async fn keep_config(&mut self, storage: &Storage) -> laravel::Result<()> {
        let config = storage.config()?;

        if config == self.decrypted()? {
            return Ok(());
        }

        let encrypted = self.encrypted(&config)?;

        if update!(self.unchanged() { config: &encrypted }).await? > 0 {
            self.config = encrypted;
        }

        Ok(())
    }

    /// The row, as long as its settings are still the ones that were loaded.
    fn unchanged(&self) -> db::Builder<Self> {
        Self::query()
            .filter(Self::id.eq(self.id))
            .filter(Self::config.eq(self.config.clone()))
    }

    fn encrypted(&self, config: &str) -> laravel::Result<String> {
        if config == self.decrypted()? {
            Ok(self.config.clone())
        } else {
            crypt::encrypt_string(config)
        }
    }
}

impl BackupPlan {
    /// Where its databases are, for a plan that backs up databases.
    pub fn place(&self) -> Option<&Place> {
        match &self.source {
            BackupSource::Database(place) => Some(place),
            BackupSource::Paths { .. } | BackupSource::Volume { .. } => None,
        }
    }

    pub async fn latest_backup(&self) -> laravel::Result<Option<Backup>> {
        Backup::query()
            .filter(Backup::backup_plan_id.eq(self.id))
            .latest(Backup::started_at)
            .latest(Backup::id)
            .first()
            .await
    }

    pub fn is_due(&self, latest: Option<&Backup>) -> laravel::Result<bool> {
        self.timing()
            .is_due(latest.map(|backup| (backup.status, backup.started_at)))
    }

    pub fn is_overdue(&self, finished: &Backup, scheduled_since: Timestamp) -> laravel::Result<bool> {
        self.timing().is_overdue(finished.started_at, scheduled_since)
    }

    pub fn schedule(&self) -> String {
        self.timing().describe()
    }

    fn timing(&self) -> Timing<'_> {
        Timing {
            frequency: self.frequency,
            hour: self.hour,
            timezone: &self.timezone,
        }
    }
}

/// When a plan makes backups, which the plans of clients' databases and of Layer8 itself share.
#[derive(Clone, Copy)]
pub struct Timing<'a> {
    pub frequency: Frequency,
    /// The hour of the day in `timezone`.
    pub hour: i8,
    pub timezone: &'a str,
}

impl Timing<'_> {
    /// Whether a backup should start now, after the latest one with its status and its start. One that
    /// was missed because nothing was running is caught up on, and one that failed is tried again.
    pub fn is_due(&self, latest: Option<(BackupStatus, Timestamp)>) -> laravel::Result<bool> {
        let Some((status, started_at)) = latest else {
            return Ok(true);
        };
        let now = laravel::now();
        let is_overdue = started_at < self.last_moment(&now)?.timestamp();
        let may_retry = started_at <= (now - RETRY_AFTER_HOURS.hours()).timestamp();

        Ok(match status {
            BackupStatus::Running => false,
            BackupStatus::Succeeded => is_overdue,
            BackupStatus::Failed => is_overdue || may_retry,
        })
    }

    /// Whether there should have been a newer backup than the one that started at `started_at` by now.
    /// The scheduler gets the time to catch up on what was missed before `scheduled_since`.
    pub fn is_overdue(&self, started_at: Timestamp, scheduled_since: Timestamp) -> laravel::Result<bool> {
        let limit = laravel::now() - START_WITHIN_HOURS.hours();

        Ok(scheduled_since < limit.timestamp() && started_at < self.last_moment(&limit)?.timestamp())
    }

    /// Says when backups are made, such as "Every day at 02.00".
    pub fn describe(&self) -> String {
        let hour = format!("{:02}.00", self.hour);

        match self.frequency {
            Frequency::Hourly => lang::get!("Every hour"),
            Frequency::Daily => lang::get!("Every day at :hour", hour = hour),
            Frequency::Weekly => lang::get!("Every Sunday at :hour", hour = hour),
        }
    }

    /// The latest moment at which a backup was planned.
    fn last_moment(&self, now: &ZonedDateTime) -> laravel::Result<ZonedDateTime> {
        let now = now.in_tz(self.timezone)?;
        let this_hour = now.with().minute(0).second(0).subsec_nanosecond(0);

        let (moment, period) = match self.frequency {
            Frequency::Hourly => return Ok(this_hour.build()?),
            Frequency::Daily => (this_hour.hour(self.hour).build()?, 1.days()),
            Frequency::Weekly => {
                let days = i64::from(now.weekday().to_sunday_zero_offset());

                (this_hour.hour(self.hour).build()? - days.days(), 7.days())
            }
        };

        Ok(if moment > now { moment - period } else { moment })
    }
}

impl Engine {
    pub fn name(self) -> &'static str {
        match self {
            Self::Postgres => "PostgreSQL",
            Self::Mysql => "MySQL",
        }
    }

    /// What its backups are called, so that they're recognized without Layer8.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Postgres => "dump",
            Self::Mysql => "sql.gz",
        }
    }
}

impl Backup {
    /// Tells only that it failed, for someone who wasn't given its storage: why it failed can name
    /// what is in there.
    pub fn hide_failures(&mut self) {
        if self.failure.is_some() {
            self.failure = Some(lang::get!("The backup failed. An admin can see why."));
        }
        if self.test_failure.is_some() {
            self.test_failure = Some(lang::get!("Trying out the restore failed. An admin can see why."));
        }
    }

    /// Whether it has been running for longer than its job may, so nothing works on it anymore.
    pub fn should_be_finished(&self) -> bool {
        self.started_at < (laravel::now() - BACKUP_TIMEOUT_HOURS.hours()).timestamp()
    }

    /// The latest backup of every plan that is over.
    pub async fn latest_finished() -> laravel::Result<Vec<Self>> {
        db::query!(
            "SELECT * FROM (
                 SELECT backups.*, row_number() OVER (PARTITION BY backup_plan_id ORDER BY started_at DESC, id DESC) AS nth
                 FROM backups WHERE status <> 'running'
             ) AS finished WHERE nth = 1"
        )
        .select_as()
        .await
    }

    /// The latest backup of every plan that was tried out.
    pub async fn latest_tested() -> laravel::Result<Vec<Self>> {
        db::query!(
            "SELECT * FROM (
                 SELECT backups.*, row_number() OVER (PARTITION BY backup_plan_id ORDER BY tested_at DESC, id DESC) AS nth
                 FROM backups WHERE tested_at IS NOT NULL
             ) AS tested WHERE nth = 1"
        )
        .select_as()
        .await
    }

    /// Records that a backup begins, with what its storage encrypts new backups with now.
    pub async fn start(plan: &BackupPlan) -> laravel::Result<Self> {
        let destination = BackupDestination::find_or_fail(plan.backup_destination_id).await?;

        create!(Self {
            backup_plan_id: plan.id,
            backup_destination_id: plan.backup_destination_id,
            status: BackupStatus::Running,
            started_at: laravel::now().timestamp(),
            encryption_key_id: destination.encryption_key_id,
        })
        .await
    }
}
