//! What is a backup when someone looks through a storage. One storage keeps the backups of several clients, so
//! nobody but an admin learns of one, through whichever storage reaches it, and nobody changes them in the file
//! manager, because backups have their own retention. Nothing else is kept from anyone.
//!
//! Two things tell a backup. Where Layer8 put it: the folders of its plans and of its own backups, of the
//! backups that it knows, and of those it remembers after their plan, server, or store went. Each is compared
//! with the folder that someone opened as the folder that `rclone` really reaches, at which computer or account
//! and from where. When two storages may be at one place but can't be lined up for certain, a path that may be a
//! backup at some depth is one. And the names that Layer8 gives its backups, which tell those that it forgot.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::time::Duration;

use crate::actions::SELF_BACKUP_FOLDER;
use crate::actions::back_up::{file_name, is_dump};
use crate::actions::self_backup::is_self_backup;
use crate::models::{Backup, BackupDestination, BackupPlace, BackupPlan, ComputeNode, DestinationKind, SelfBackup};
use crate::support::rclone::{Alignment, Host, Place, StoragePath, names_of};

/// How long the address of a computer may take to be looked up.
const LOOKUP_LIMIT: Duration = Duration::from_secs(2);

/// The backups in sight where a storage is looked through.
#[derive(Clone, Debug, Default)]
pub struct BackupFolders {
    /// Where looking through starts, by its names at its place.
    root: Vec<String>,
    kept: Vec<Kept>,
}

/// A backup, or a folder of them, by its names at its place.
#[derive(Clone, Debug)]
struct Kept {
    names: Vec<String>,
    is_file: bool,
    /// How the place of the storage that is looked through lies to it.
    alignment: Alignment,
}

/// Where a storage is looked through, for `rclone` after the name of the place, and where its own folder is
/// below that. That's its whole bucket at S3, whose keys often may not list the others, the root of the server
/// when its folder starts there, and else wherever its login starts.
pub fn start_folder(destination: &BackupDestination) -> (String, Vec<String>) {
    let mut names: Vec<String> = destination
        .folder
        .split('/')
        .filter(|name| !name.is_empty() && *name != ".")
        .map(str::to_owned)
        .collect();

    match destination.kind {
        DestinationKind::S3 if !names.is_empty() => (names.remove(0), names),
        _ if destination.folder.starts_with('/') => ("/".to_owned(), names),
        _ => (String::new(), names),
    }
}

/// The backups that someone could reach where `destination` is looked through, with `config` as its settings.
pub async fn backup_folders(destination: &BackupDestination, config: &str) -> laravel::Result<BackupFolders> {
    let (start, _) = start_folder(destination);
    let looked_through = Place::of(config, &start);
    let mut places = Vec::new();

    for storage in BackupDestination::query().get().await? {
        let place = match storage.id == destination.id {
            true => Place::of(config, &storage.folder),
            false => storage.decrypted().map_or_else(
                |_| Place::of("", &storage.folder),
                |config| Place::of(&config, &storage.folder),
            ),
        };
        places.push((place, kept_in(&storage).await?));
    }

    let addresses = addresses_of(&looked_through, places.iter().map(|(place, _)| place)).await;
    let same_computer = |one: &str, other: &str| match (addresses.get(one), addresses.get(other)) {
        _ if one == other => Some(true),
        (Some(Some(one)), Some(Some(other))) => Some(!one.is_disjoint(other)),
        _ => None,
    };
    let mut kept = Vec::new();

    for (place, backups) in places {
        let Some(alignment) = looked_through.alignment(&place, same_computer) else {
            continue;
        };

        kept.extend(backups.into_iter().map(|(names, is_file)| Kept {
            names: [place.names.clone(), names].concat(),
            is_file,
            alignment,
        }));
    }

    Ok(BackupFolders {
        root: looked_through.names,
        kept,
    })
}

/// Where a storage keeps backups, below its folder: Layer8's own, one folder for each server whose databases are
/// backed up there, the backups that are kept there, and the folders that Layer8 remembers having put backups in.
/// Whether each is a file.
async fn kept_in(destination: &BackupDestination) -> laravel::Result<Vec<(Vec<String>, bool)>> {
    let servers: Vec<u64> = BackupPlan::query()
        .filter(BackupPlan::backup_destination_id.eq(destination.id))
        .pluck(BackupPlan::compute_node_id)
        .await?;
    let server_names: Vec<String> = ComputeNode::query()
        .filter(ComputeNode::id.is_in(servers))
        .pluck(ComputeNode::name)
        .await?;
    let remembered: Vec<String> = BackupPlace::query()
        .filter(BackupPlace::backup_destination_id.eq(destination.id))
        .pluck(BackupPlace::path)
        .await?;
    let files: Vec<String> = Backup::query()
        .filter(Backup::backup_destination_id.eq(destination.id))
        .get()
        .await?
        .into_iter()
        .flat_map(|backup| backup.files.0)
        .map(|file| file.path)
        .collect();
    let own: Vec<String> = SelfBackup::query()
        .filter(SelfBackup::backup_destination_id.eq(destination.id))
        .get()
        .await?
        .into_iter()
        .filter_map(|backup| backup.path)
        .collect();
    let folders = [SELF_BACKUP_FOLDER.to_owned()]
        .into_iter()
        .chain(server_names.iter().map(|name| file_name(name)))
        .chain(remembered)
        .chain(
            files
                .iter()
                .filter_map(|path| path.split('/').next().map(str::to_owned)),
        )
        .map(|folder| (names_of(&folder), false));
    let files = files.iter().chain(&own).map(|path| (names_of(path), true));
    let kept: BTreeSet<(Vec<String>, bool)> = folders.chain(files).filter(|(names, _)| !names.is_empty()).collect();

    Ok(kept.into_iter().collect())
}

/// The addresses of the computers that may be the one looked through, by their names, or `None` for a name that
/// couldn't be looked up. Only names that aren't the same need it.
async fn addresses_of<'a>(
    looked_through: &Place,
    places: impl Iterator<Item = &'a Place>,
) -> BTreeMap<String, Option<BTreeSet<IpAddr>>> {
    let Host::Computer(own) = &looked_through.host else {
        return BTreeMap::new();
    };
    let mut names: BTreeSet<&str> = places
        .filter_map(|place| match &place.host {
            Host::Computer(name) if name != own => Some(name.as_str()),
            _ => None,
        })
        .collect();
    let mut addresses = BTreeMap::new();

    if names.is_empty() {
        return addresses;
    }
    names.insert(own);
    for name in names {
        let found = tokio::time::timeout(LOOKUP_LIMIT, tokio::net::lookup_host((name, 0)))
            .await
            .ok()
            .and_then(Result::ok)
            .map(|found| found.map(|address| address.ip()).collect());
        addresses.insert(name.to_owned(), found);
    }

    addresses
}

impl BackupFolders {
    /// Whether what is at a path is a backup, or inside a folder of them.
    pub fn hold(&self, path: &StoragePath) -> bool {
        let names = self.names_of(path);

        is_named_like_one(path) || self.kept.iter().any(|kept| kept.holds(&names))
    }

    /// Whether a backup may be inside this folder.
    pub fn are_below(&self, path: &StoragePath) -> bool {
        let names = self.names_of(path);

        self.kept.iter().any(|kept| kept.is_below(&names))
    }

    fn names_of(&self, path: &StoragePath) -> Vec<String> {
        let names = path.names().iter().map(|name| name.to_lowercase());

        self.root.iter().cloned().chain(names).collect()
    }
}

impl Kept {
    /// Whether a path, by its names at its place, may be this backup or inside it. When the two places line up at
    /// a depth that isn't known, the backup may lie anywhere below, or the place may start inside the backup's
    /// folders. A single name is too little to tell that a place starts inside a folder of backups, unless it's
    /// the name of a backup itself.
    fn holds(&self, path: &[String]) -> bool {
        let names = self.names.as_slice();
        let contains = || path.windows(names.len()).any(|part| part == names);
        let starts_with_end = || {
            (1..names.len())
                .filter(|&cut| self.is_file || names.len() - cut > 1)
                .any(|cut| path.starts_with(&names[cut..]))
        };

        match self.alignment {
            Alignment::Same => path.starts_with(names),
            Alignment::Above => contains(),
            Alignment::Below => path.starts_with(names) || starts_with_end(),
            Alignment::Unknown => contains() || starts_with_end(),
        }
    }

    /// Whether this may be inside a folder, by its names at its place.
    fn is_below(&self, path: &[String]) -> bool {
        let names = self.names.as_slice();
        let is_deeper = |rest: &[String]| rest.len() > path.len() && rest.starts_with(path);
        let continues = || (1..=path.len()).any(|overlap| overlap < names.len() && path.ends_with(&names[..overlap]));
        let inside_from = || (1..names.len()).any(|cut| is_deeper(&names[cut..]));

        match self.alignment {
            Alignment::Same => is_deeper(names),
            Alignment::Above => is_deeper(names) || continues(),
            Alignment::Below => is_deeper(names) || inside_from(),
            Alignment::Unknown => continues() || inside_from(),
        }
    }
}

/// Whether a file has a name that Layer8 gives its backups, in the folder that it puts them in.
fn is_named_like_one(path: &StoragePath) -> bool {
    let names = path.names();
    let (Some(name), Some(folder)) = (names.last(), names.iter().rev().nth(1)) else {
        return false;
    };

    match folder.eq_ignore_ascii_case(SELF_BACKUP_FOLDER) {
        true => is_self_backup(name),
        false => is_dump(folder, name),
    }
}
