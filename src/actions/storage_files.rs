//! The file manager of a storage: what someone finds there, and what they may change. Someone who isn't an
//! admin never learns that backups are kept there, and nobody changes them here.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::pin::Pin;
use std::time::Duration;

use laravel::axum::body::Bytes;
use laravel::lang;
use laravel::stream::Stream;
use serde::Serialize;

use crate::actions::{BackupFolders, backup_folders, start_folder};
use crate::config::services::Rclone;
use crate::models::{BackupDestination, Change, ChangeAction, Clearance, Role};
use crate::support::rclone::{self, Failure, FileEntry, Place, Storage, StoragePath};

/// How many results a search below a folder finds at most.
const SEARCH_LIMIT: usize = 200;

/// How long a search below a folder looks, within the time that a page has.
const SEARCH_TIME: Duration = Duration::from_secs(20);

/// How many files are counted at most before a copy, which is then said to be larger.
const MEASURE_LIMIT: usize = 100_000;

/// A storage as someone looks through it.
pub struct Files {
    destination: BackupDestination,
    storage: Storage,
    backups: BackupFolders,
    /// Admins see where backups are kept, which nobody else may know.
    sees_backups: bool,
}

/// A file or folder as the file manager shows it.
#[derive(Clone, Debug, Serialize)]
pub struct Shown {
    pub name: String,
    pub path: StoragePath,
    pub is_folder: bool,
    pub size: Option<u64>,
    pub modified_at: Option<String>,
    /// A backup or a folder of them, which only admins see, and only read.
    pub is_backup: bool,
    /// A folder with backups inside, which stay when it's deleted.
    pub holds_backups: bool,
}

/// What a search found, and whether it looked everywhere.
#[derive(Serialize)]
pub struct Searched {
    pub entries: Vec<Shown>,
    pub is_complete: bool,
}

/// What someone may copy from a path: the file there, or the files that they find below the folder there.
pub struct Offered {
    /// The files by their paths, with their sizes where the storage tells them.
    pub files: Vec<(StoragePath, Option<u64>)>,
    pub folders: Vec<StoragePath>,
    /// Files whose names can't be a path, as the storage told them, such as one with a line break.
    pub unnamed: Vec<String>,
}

/// How much a copy of a path would be, as far as it was counted in the time that a page has.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Measured {
    pub files: u64,
    pub bytes: u64,
    /// Files whose size the storage doesn't tell, such as a Google Doc.
    pub unknown: u64,
    pub is_complete: bool,
}

type Answer<'a, T> = Pin<Box<dyn Future<Output = Result<T, Failure>> + Send + 'a>>;

impl Files {
    /// Opens a storage for someone who may look through it, or says in words why its files can't be shown.
    pub async fn open(destination: BackupDestination, access: &Clearance) -> laravel::Result<Result<Self, String>> {
        let Ok(config) = destination.decrypted() else {
            return Ok(Err(lang::get!(
                "APP_KEY doesn't open the settings of :storage.",
                storage = destination.name.clone()
            )));
        };

        if rclone::reaches_this_computer(&config) {
            return Ok(Err(lang::get!(
                "The files of the computer that Layer8 runs on aren't shown here."
            )));
        }

        let (root, _) = start_folder(&destination);

        Ok(Ok(Self {
            storage: Storage::open(&config, &root)?,
            backups: backup_folders(&destination, &config).await?,
            sees_backups: access.role == Role::Admin,
            destination,
        }))
    }

    /// Whether a folder is one of backups, which nobody uploads into.
    pub fn is_backup_folder(&self, folder: &StoragePath) -> bool {
        self.backups.hold(folder)
    }

    /// What is in a folder, or `None` when there's no such folder for this person.
    pub async fn list(&mut self, folder: &StoragePath) -> laravel::Result<Result<Option<Vec<Shown>>, String>> {
        if self.is_hidden(folder) {
            return Ok(Ok(None));
        }

        let listed = match self.storage.entries(folder).await {
            Ok(Some(entries)) => entries,
            Ok(None) => return Ok(Ok(None)),
            Err(failure) => return Ok(Err(self.told(failure))),
        };
        for entry in listed.iter().filter(|entry| entry.is_left_behind()) {
            if let Some(path) = entry.at(folder) {
                // Another try comes with the next look...
                let _ = self.storage.delete_file(&path).await;
            }
        }
        let had_entries = listed
            .iter()
            .any(|entry| !entry.is_uploading() && entry.at(folder).is_some());
        let shown = self.shown(folder, listed).await;
        self.keep_login().await?;

        Ok(shown
            .map(|entries| {
                let hidden_parent = !self.sees_backups
                    && !folder.is_root()
                    && entries.is_empty()
                    && (had_entries || self.backups.are_below(folder));

                (!hidden_parent).then_some(entries)
            })
            .map_err(|failure| self.told(failure)))
    }

    /// What has one of these names in a folder, as this person sees it.
    pub async fn taken(
        &mut self,
        folder: &StoragePath,
        names: &[String],
    ) -> laravel::Result<Result<Vec<Shown>, String>> {
        Ok(self.list(folder).await?.map(|entries| {
            entries
                .unwrap_or_default()
                .into_iter()
                .filter(|entry| names.contains(&entry.name))
                .collect()
        }))
    }

    /// The files and folders below a folder whose names hold these words.
    pub async fn search(&mut self, folder: &StoragePath, words: &str) -> laravel::Result<Result<Searched, String>> {
        if self.is_hidden(folder) {
            return Ok(Ok(Searched {
                entries: Vec::new(),
                is_complete: true,
            }));
        }

        let words = words.to_lowercase();
        let matches = |entry: &FileEntry| {
            entry.name.to_lowercase().contains(&words) && entry.at(folder).is_some_and(|path| !self.is_hidden(&path))
        };
        let found = match self.storage.search(folder, matches, SEARCH_LIMIT, SEARCH_TIME).await {
            Ok(found) => found,
            Err(failure) => return Ok(Err(self.told(failure))),
        };
        let shown = self.shown(folder, found.entries).await;
        self.keep_login().await?;

        Ok(shown
            .map(|entries| Searched {
                entries,
                is_complete: found.is_complete,
            })
            .map_err(|failure| self.told(failure)))
    }

    /// The file at a path, or `None` when there's no such file for this person.
    pub async fn file(&mut self, path: &StoragePath) -> laravel::Result<Result<Option<FileEntry>, String>> {
        Ok(self
            .found(path)
            .await?
            .map(|entry| entry.filter(|entry| !entry.is_folder)))
    }

    /// The contents of a file as they're read. Dropping them stops reading.
    pub fn fetch(
        self,
        path: &StoragePath,
        size: Option<u64>,
    ) -> Result<impl Stream<Item = laravel::Result<Bytes>> + Send + 'static, String> {
        let refused = |failure| told(failure, &self.destination, self.sees_backups);

        self.storage.fetch(path, size).map_err(refused)
    }

    /// Keeps what someone uploads at a path, and writes down that they did.
    pub async fn upload<S, E>(
        &mut self,
        path: &StoragePath,
        contents: S,
        replaces: bool,
    ) -> laravel::Result<Result<u64, String>>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
    {
        if let Err(refusal) = self.refuse_change(path) {
            return Ok(Err(refusal));
        }

        let existing = match self.storage.entry(path).await {
            Ok(existing) => existing,
            Err(failure) => return Ok(Err(self.told(failure))),
        };
        if existing.as_ref().is_some_and(|entry| entry.is_folder) {
            let name = path.name().unwrap_or_default();
            return Ok(Err(lang::get!("There's a folder called :name here.", name = name)));
        }

        let size = match self.storage.keep(path, contents, upload_limit(), replaces).await {
            Ok(size) => size,
            Err(failure) => {
                // A server may let go of the old file before the new one takes its place, and then fail...
                if existing.is_some() && matches!(self.storage.entry(path).await, Ok(None)) {
                    let summary = lang::get!(
                        ":path was deleted from :storage, and the new file couldn't take its place.",
                        path = path.to_string(),
                        storage = self.destination.name.clone()
                    );
                    Change::record_about(&self.destination, ChangeAction::Delete, summary).await?;
                }

                return Ok(Err(self.told(failure)));
            }
        };
        self.keep_login().await?;
        let summary = lang::get!(
            ":path was uploaded to :storage.",
            path = path.to_string(),
            storage = self.destination.name.clone()
        );
        Change::record_about(&self.destination, ChangeAction::Upload, summary).await?;

        Ok(Ok(size))
    }

    /// Deletes a file, or a folder with everything in it but backups, and writes down that it was, also when only
    /// a part of a folder went before something failed.
    pub async fn delete(&mut self, path: &StoragePath) -> laravel::Result<Result<(), String>> {
        if let Err(refusal) = self.refuse_change(path) {
            return Ok(Err(refusal));
        }

        let entry = match self.storage.entry(path).await {
            Ok(Some(entry)) => entry,
            Ok(None) => return Ok(Err(gone())),
            Err(failure) => return Ok(Err(self.told(failure))),
        };
        let deleted = match entry.is_folder {
            true => self.delete_folder(path).await,
            false => self.storage.delete_file(path).await.map_err(Unfinished::untouched),
        };
        self.keep_login().await?;
        let (shown, storage) = (path.to_string(), self.destination.name.clone());
        let summary = match &deleted {
            Ok(()) if entry.is_folder => Some(lang::get!(
                "The folder :path was deleted from :storage.",
                path = shown,
                storage = storage
            )),
            Ok(()) => Some(lang::get!(
                ":path was deleted from :storage.",
                path = shown,
                storage = storage
            )),
            Err(unfinished) if unfinished.is_partly => Some(lang::get!(
                "Part of the folder :path was deleted from :storage before it failed.",
                path = shown,
                storage = storage
            )),
            Err(_) => None,
        };
        if let Some(summary) = summary {
            Change::record_about(&self.destination, ChangeAction::Delete, summary).await?;
        }

        Ok(deleted.map_err(|unfinished| self.told(unfinished.failure)))
    }

    pub fn destination(&self) -> &BackupDestination {
        &self.destination
    }

    /// The file or folder at a path, or `None` when there's nothing there for this person.
    pub async fn found(&mut self, path: &StoragePath) -> laravel::Result<Result<Option<FileEntry>, String>> {
        if path.is_root() || self.is_hidden(path) {
            return Ok(Ok(None));
        }

        let found = async {
            let Some(entry) = self.storage.entry(path).await? else {
                return Ok(None);
            };

            if self.is_visible(path, entry.is_folder, true).await? {
                Ok(Some(entry))
            } else {
                Ok(None)
            }
        }
        .await;
        self.keep_login().await?;

        Ok(found.map_err(|failure| self.told(failure)))
    }

    /// The files that this person may copy from a path. Below a folder, backups stay behind for whoever doesn't
    /// see them, as they do in a listing.
    pub async fn offered(&mut self, path: &StoragePath) -> laravel::Result<Result<Option<Offered>, String>> {
        let entry = match self.found(path).await? {
            Ok(Some(entry)) => entry,
            other => return Ok(other.map(|_| None)),
        };
        if !entry.is_folder {
            return Ok(Ok(Some(Offered {
                files: vec![(path.clone(), entry.size())],
                folders: Vec::new(),
                unnamed: Vec::new(),
            })));
        }

        let inside = match self.storage.everything_in(path).await {
            Ok(inside) => inside.unwrap_or_default(),
            Err(failure) => return Ok(Err(self.told(failure))),
        };
        let mut offered = Offered {
            files: Vec::new(),
            folders: vec![path.clone()],
            unnamed: Vec::new(),
        };
        let mut folders = Vec::new();
        let mut nonempty = BTreeSet::new();
        let mut public_children = BTreeSet::new();
        for entry in inside {
            match entry.at(path) {
                Some(at) => {
                    nonempty.insert(at.parent());
                    if self.is_hidden(&at) || entry.is_uploading() {
                        continue;
                    }
                    if entry.is_folder {
                        folders.push(at);
                    } else {
                        public_children.insert(at.parent());
                        offered.files.push((at, entry.size()));
                    }
                }
                None if !entry.is_folder && !entry.is_uploading() && !self.hides_any_folder_of(path, &entry.path) => {
                    offered.unnamed.push(entry.path);
                }
                None => {}
            }
        }

        folders.sort_by_key(|folder| Reverse(folder.names().len()));
        for folder in folders {
            if self.sees_backups
                || public_children.contains(&folder)
                || (!nonempty.contains(&folder) && !self.backups.are_below(&folder))
            {
                public_children.insert(folder.parent());
                offered.folders.push(folder);
            }
        }
        self.keep_login().await?;

        Ok(Ok(Some(offered)))
    }

    /// How much this person would copy from a path, counted for as long as a page may wait.
    pub async fn measure(&mut self, path: &StoragePath) -> laravel::Result<Result<Option<Measured>, String>> {
        let entry = match self.found(path).await? {
            Ok(Some(entry)) => entry,
            other => return Ok(other.map(|_| None)),
        };
        let sized = |sizes: Vec<Option<u64>>, is_complete: bool| Measured {
            files: sizes.len() as u64,
            bytes: sizes.iter().flatten().sum(),
            unknown: sizes.iter().filter(|size| size.is_none()).count() as u64,
            is_complete,
        };
        if !entry.is_folder {
            return Ok(Ok(Some(sized(vec![entry.size()], true))));
        }

        let is_offered = |entry: &FileEntry| {
            !entry.is_folder && !entry.is_uploading() && entry.at(path).is_some_and(|file| !self.is_hidden(&file))
        };
        let found = match self.storage.search(path, is_offered, MEASURE_LIMIT, SEARCH_TIME).await {
            Ok(found) => found,
            Err(failure) => return Ok(Err(self.told(failure))),
        };
        let sizes = found.entries.iter().map(FileEntry::size).collect();

        Ok(Ok(Some(sized(sizes, found.is_complete))))
    }

    /// Why nothing may be copied into a folder: it's among backups, or it isn't there.
    pub async fn refuse_copy_into(&mut self, folder: &StoragePath) -> laravel::Result<Result<(), String>> {
        if self.backups.hold(folder) {
            return Ok(Err(match self.sees_backups {
                true => keeps_backups(),
                false => gone(),
            }));
        }
        if folder.is_root() {
            return Ok(Ok(()));
        }

        let found = async {
            let is_folder = self.storage.entry(folder).await?.is_some_and(|entry| entry.is_folder);

            Ok(is_folder && self.is_visible(folder, true, false).await?)
        }
        .await;
        self.keep_login().await?;

        Ok(match found {
            Ok(true) => Ok(()),
            Ok(false) => Err(gone()),
            Err(failure) => Err(self.told(failure)),
        })
    }

    /// Whether a copy may put a file at a path, which nobody may among backups.
    pub fn may_receive(&self, path: &StoragePath) -> bool {
        !self.backups.hold(path)
    }

    /// Why a copy can't land somewhere, which tells someone who doesn't see backups nothing about them.
    pub fn refuse_landing(&self) -> String {
        match self.sees_backups {
            true => keeps_backups(),
            false => lang::get!("A copy can't be put there. Choose another folder."),
        }
    }

    pub async fn present(&self, path: &StoragePath, deep: bool) -> Result<Vec<StoragePath>, String> {
        let listed = if deep {
            match self.storage.entry(path).await {
                Ok(Some(entry)) if entry.is_folder => self.storage.everything_in(path).await,
                Ok(Some(_)) => return Ok(vec![path.clone()]),
                Ok(None) => return Ok(Vec::new()),
                Err(failure) => return Err(self.told(failure)),
            }
        } else {
            self.storage.entries(path).await
        };

        Ok(listed
            .map_err(|failure| self.told(failure))?
            .unwrap_or_default()
            .into_iter()
            .filter(|entry| !entry.is_folder)
            .filter_map(|entry| entry.at(path))
            .collect())
    }

    pub async fn make_folder(&mut self, path: &StoragePath) -> laravel::Result<Result<(), String>> {
        if path.is_root() || !self.may_receive(path) {
            return Ok(Ok(()));
        }

        let made = self.storage.make_folder(path).await;
        self.keep_login().await?;

        Ok(made.map_err(|failure| self.told(failure)))
    }

    /// Deletes files for good, as far as that works. Nothing tells anyone of them.
    pub async fn forget(&self, paths: &[StoragePath]) {
        for path in paths {
            if let Err(failure) = self.storage.delete_file(path).await {
                tracing::warn!(?failure, "a part that a copy left couldn't be deleted");
            }
        }
    }

    /// The settings as `rclone` left them and where the storage is looked through, for a copy that reads two
    /// storages at once.
    pub fn reach(&self) -> laravel::Result<(String, String)> {
        Ok((self.storage.config()?, start_folder(&self.destination).0))
    }

    /// Where the storage really is when it's looked through.
    pub fn place(&self) -> laravel::Result<Place> {
        let (config, root) = self.reach()?;

        Ok(Place::of(&config, &root))
    }

    /// Goes on with the settings that a copy left, and keeps a login that it renewed.
    pub async fn continue_with(&mut self, config: &str) -> laravel::Result<()> {
        self.storage = Storage::open(config, &start_folder(&self.destination).0)?;

        self.keep_login().await
    }

    /// Whether what is at a path is kept from this person, as backups are from whoever isn't an admin.
    fn is_hidden(&self, path: &StoragePath) -> bool {
        !self.sees_backups && self.backups.hold(path)
    }

    /// Whether a file that can't be named lies in a folder that this person doesn't see, as far as its folders
    /// can be named.
    fn hides_any_folder_of(&self, folder: &StoragePath, path: &str) -> bool {
        let mut reached = folder.clone();

        for name in path.split('/') {
            match reached.join(name) {
                Some(next) if self.is_hidden(&next) => return true,
                Some(next) => reached = next,
                None => return false,
            }
        }

        false
    }

    /// Why nobody may upload to a path or delete it here, which tells someone who doesn't see backups nothing
    /// that a missing file wouldn't.
    fn refuse_change(&self, path: &StoragePath) -> Result<(), String> {
        match (path.is_root(), self.backups.hold(path), self.sees_backups) {
            (true, _, _) => Err(lang::get!("Choose a file or a folder in the storage.")),
            (_, true, true) => Err(keeps_backups()),
            (_, true, false) => Err(gone()),
            _ => Ok(()),
        }
    }

    async fn shown(&self, folder: &StoragePath, entries: Vec<FileEntry>) -> Result<Vec<Shown>, Failure> {
        let mut shown = Vec::new();

        for entry in entries.into_iter().filter(|entry| !entry.is_uploading()) {
            let Some(path) = entry.at(folder) else { continue };

            if self.is_visible(&path, entry.is_folder, false).await? {
                shown.push(Shown {
                    is_backup: self.sees_backups && self.backups.hold(&path),
                    holds_backups: self.sees_backups && entry.is_folder && self.backups.are_below(&path),
                    size: entry.size(),
                    name: entry.name,
                    is_folder: entry.is_folder,
                    modified_at: entry.modified_at,
                    path,
                });
            }
        }

        Ok(shown)
    }

    /// Whether someone finds this file or folder. Without the backups, a folder that only holds them wouldn't
    /// be there, as at S3, where a folder is only the start of the names of the files in it.
    fn is_visible<'a>(&'a self, path: &'a StoragePath, is_folder: bool, look_for_untracked: bool) -> Answer<'a, bool> {
        Box::pin(async move {
            if self.sees_backups {
                return Ok(true);
            }
            if self.backups.hold(path) {
                return Ok(false);
            }
            let may_hold_backups = self.backups.are_below(path);
            if !is_folder || (!look_for_untracked && !may_hold_backups) {
                return Ok(true);
            }

            let entries = self.storage.entries(path).await?.unwrap_or_default();
            if entries.is_empty() {
                return Ok(!may_hold_backups);
            }
            for entry in entries.into_iter().filter(|entry| !entry.is_uploading()) {
                if let Some(inside) = entry.at(path)
                    && self.is_visible(&inside, entry.is_folder, look_for_untracked).await?
                {
                    return Ok(true);
                }
            }

            Ok(false)
        })
    }

    /// Deletes a folder with everything in it but what may be a backup, which is looked for at every depth, because
    /// a backup can lie where no plan says. A folder that holds nothing else isn't deleted at all.
    async fn delete_folder(&self, folder: &StoragePath) -> Result<(), Unfinished> {
        let inside: Vec<(StoragePath, bool)> = self
            .storage
            .everything_in(folder)
            .await
            .map_err(Unfinished::untouched)?
            .unwrap_or_default()
            .into_iter()
            .filter_map(|entry| Some((entry.at(folder)?, entry.is_folder)))
            .collect();
        let kept: Vec<&StoragePath> = inside
            .iter()
            .map(|(path, _)| path)
            .filter(|path| self.backups.hold(path))
            .collect();

        if kept.is_empty() {
            return match self.storage.delete_folder(folder).await {
                Ok(()) => Ok(()),
                Err(failure) => Err(self.unfinished(folder, inside.len(), failure).await),
            };
        }

        let holds_kept = |path: &StoragePath| kept.iter().any(|backup| backup.is_inside(path));
        let is_deleted = |path: &StoragePath| !self.backups.hold(path) && !holds_kept(path);
        // What goes with a folder that is deleted needn't be deleted by itself...
        let deleted: Vec<&(StoragePath, bool)> = inside
            .iter()
            .filter(|(path, _)| is_deleted(path) && !path.folders_in(folder).any(|above| is_deleted(&above)))
            .collect();

        if deleted.is_empty() {
            return Err(Unfinished::untouched(Failure::Refused(match self.sees_backups {
                true => keeps_backups(),
                false => gone(),
            })));
        }

        for (index, (path, is_folder)) in deleted.iter().enumerate() {
            let result = match is_folder {
                true => self.storage.delete_folder(path).await,
                false => self.storage.delete_file(path).await,
            };

            if let Err(failure) = result {
                let was_inside = inside.iter().filter(|(inner, _)| inner.is_inside(path)).count();
                let is_partly = index > 0
                    || (*is_folder && self.unfinished(path, was_inside, String::new().into()).await.is_partly);

                return Err(Unfinished { failure, is_partly });
            }
        }

        Ok(())
    }

    /// Why deleting a folder failed, and whether some of what was in it went anyway.
    async fn unfinished(&self, folder: &StoragePath, before: usize, failure: Failure) -> Unfinished {
        let left = self.storage.everything_in(folder).await;
        let is_partly = !matches!(left, Ok(Some(left)) if left.len() == before);

        Unfinished { failure, is_partly }
    }

    fn told(&self, failure: Failure) -> String {
        told(failure, &self.destination, self.sees_backups)
    }

    /// Keeps a login that `rclone` renewed, unless someone saved newer settings meanwhile.
    async fn keep_login(&mut self) -> laravel::Result<()> {
        self.destination.keep_config(&self.storage).await
    }
}

/// How large an upload may be at most, in bytes.
pub fn upload_limit() -> u64 {
    laravel::config()
        .section::<Rclone>()
        .upload_limit_mb
        .saturating_mul(1024 * 1024)
}

/// What someone reads of a failure. An admin reads what the storage answered, and anyone else only that it can't
/// be reached, which tells nothing of where it is or how it's reached. What Layer8 refused, everyone reads.
fn told(failure: Failure, destination: &BackupDestination, is_admin: bool) -> String {
    match failure {
        Failure::Refused(refusal) => refusal,
        Failure::Answered(answer) if is_admin => answer,
        Failure::Answered(_) => lang::get!(
            ":storage can't be reached right now. Ask an admin to check it.",
            storage = destination.name.clone()
        ),
    }
}

fn gone() -> String {
    lang::get!("This isn't there anymore.")
}

fn keeps_backups() -> String {
    lang::get!("Backups are kept here. They're only changed by their schedule.")
}

/// Why a deletion stopped, and whether something went before it did.
struct Unfinished {
    failure: Failure,
    is_partly: bool,
}

impl Unfinished {
    fn untouched(failure: Failure) -> Self {
        Self {
            failure,
            is_partly: false,
        }
    }
}
