//! What is a backup when someone looks through a storage. One storage keeps the backups of several clients, so
//! nobody but an admin learns of one, through whichever storage reaches it, and nobody changes them in the file
//! manager, because backups have their own retention. Nothing else is kept from anyone.
//!
//! Two things tell a backup. Where Layer8 put it: the folders of its plans and of its own backups, of the
//! backups that it knows, and of those it remembers after their plan, server, or store went. Each is compared
//! with the folder that someone opened as the folder that `rclone` really reaches, at which computer or account
//! and from where. When two storages may be at one place but can't be lined up for certain, a path that may be a
//! backup at some depth is one. And the names that Layer8 gives its backups, which tell those that it forgot.
//!
//! Names that something on the way changes, as rclone crypt does, can only be read through the same change. So
//! where a storage that changes names is used for backups, its whole folder is backups to every other storage, and
//! a storage that changes names shows nothing where it may reach backups that aren't changed alike.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::time::Duration;

use crate::actions::SELF_BACKUP_FOLDER;
use crate::actions::back_up::{file_name, is_archive, is_dump};
use crate::actions::self_backup::is_self_backup;
use crate::models::{
    Backup, BackupCopy, BackupDestination, BackupPlace, BackupPlan, ComputeNode, DestinationKind, SelfBackup,
    SelfBackupPlan,
};
use crate::support::rclone::{Alignment, ENCRYPTED_SUFFIX, Host, Place, StoragePath, names_of};

/// What Layer8 adds to the name of a backup at a storage: the ending that rclone crypt gives what it encrypted,
/// the ending of one still on its way, and the ending of the key that lies beside one.
const ADDED_ENDINGS: [&str; 3] = [ENCRYPTED_SUFFIX, ".partial", ".key"];

/// How long the address of a computer may take to be looked up.
const LOOKUP_LIMIT: Duration = Duration::from_secs(2);

/// The backups in sight where a storage is looked through.
#[derive(Clone, Debug, Default)]
pub struct BackupFolders {
    /// Where looking through starts, by its names at its place.
    root: Vec<String>,
    kept: Vec<Kept>,
    /// Whether everything may be a backup, where the names of a storage can't be compared with those of backups.
    is_everything: bool,
}

/// What a storage keeps of backups, below its folder.
struct Holding {
    /// The folders that Layer8 puts backups in, and the backups that it knows, with whether each is a file.
    kept: Vec<(Vec<String>, bool)>,
    /// Whether a plan, a copy, or Layer8's own schedule uses it, or did as far as Layer8 remembers.
    is_used: bool,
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
    let own_plan = SelfBackupPlan::current().await?;
    let mut places = Vec::new();

    for storage in BackupDestination::query().get().await? {
        let place = match storage.id == destination.id {
            true => Place::of(config, &storage.folder),
            false => storage.decrypted().map_or_else(
                |_| Place::of("", &storage.folder),
                |config| Place::of(&config, &storage.folder),
            ),
        };
        places.push((place, kept_in(&storage, own_plan.as_ref()).await?));
    }

    let addresses = addresses_of(&looked_through, places.iter().map(|(place, _)| place)).await;
    let same_address = |one: &str, other: &str| shares_address(&addresses, one, other);
    let mut folders = BackupFolders {
        root: match &looked_through.through {
            Some(through) => through.names.clone(),
            None => looked_through.names.clone(),
        },
        ..BackupFolders::default()
    };

    for (place, holding) in places {
        let Some(alignment) = looked_through.alignment(&place, same_address) else {
            continue;
        };
        let kept_at = |names: &[String]| -> Vec<Kept> {
            holding
                .kept
                .iter()
                .map(|(kept, is_file)| Kept {
                    names: [names, kept].concat(),
                    is_file: *is_file,
                    alignment,
                })
                .collect()
        };
        let whole = || Kept {
            names: place.names.clone(),
            is_file: false,
            alignment,
        };

        match (&looked_through.through, &place.through) {
            (None, None) => folders.kept.extend(kept_at(&place.names)),
            (Some(_), Some(theirs)) if alignment == Alignment::Same && looked_through.reads_like(&place) => {
                folders.kept.extend(kept_at(&theirs.names));
            }
            _ if !holding.is_used => {}
            // Below where names change, backups may be under any name...
            (None, Some(_)) => folders.kept.push(whole()),
            // Names seen through a change can't be told from backups that aren't changed alike...
            (Some(_), theirs) => {
                let at_place = match theirs {
                    None => kept_at(&place.names),
                    Some(_) => vec![whole()],
                };
                folders.is_everything |= at_place
                    .iter()
                    .any(|kept| kept.holds(&looked_through.names) || kept.is_below(&looked_through.names));
            }
        }
    }

    Ok(folders)
}

/// Where a storage keeps backups, below its folder: the folders that Layer8 puts them in, and the backups and the
/// second copies that it knows are there, which lie at the same path as the first. Whether each is a file. Another
/// kind of backup adds its folders or its files here.
async fn kept_in(destination: &BackupDestination, own_plan: Option<&SelfBackupPlan>) -> laravel::Result<Holding> {
    let id = destination.id;
    let copies = BackupCopy::query()
        .filter(BackupCopy::backup_destination_id.eq(id))
        .get()
        .await?;
    let copied: Vec<u64> = copies.iter().filter_map(|copy| copy.backup_id).collect();
    let copied_own: Vec<u64> = copies.iter().filter_map(|copy| copy.self_backup_id).collect();
    let backups = Backup::query()
        .filter(Backup::backup_destination_id.eq(id) | Backup::id.is_in(copied))
        .get()
        .await?;
    // Also of Layer8's own backups that failed after their file got its name...
    let own = SelfBackup::query()
        .filter(SelfBackup::backup_destination_id.eq(id) | SelfBackup::id.is_in(copied_own))
        .get()
        .await?;
    let files: Vec<String> = backups
        .into_iter()
        .flat_map(|backup| backup.files.0)
        .map(|file| file.path().to_owned())
        .chain(own.into_iter().filter_map(|backup| backup.path))
        .collect();
    let used = [
        server_folders(id).await?,
        BackupPlace::query()
            .filter(BackupPlace::backup_destination_id.eq(id))
            .pluck(BackupPlace::path)
            .await?,
        files
            .iter()
            .filter_map(|path| path.split('/').next().map(str::to_owned))
            .collect(),
    ]
    .concat();
    let uses_own_plan =
        own_plan.is_some_and(|plan| plan.backup_destination_id == id || plan.copy_destination_id == Some(id));
    let kept: BTreeSet<(Vec<String>, bool)> = [SELF_BACKUP_FOLDER.to_owned()]
        .iter()
        .chain(&used)
        .map(|folder| (names_of(folder), false))
        .chain(files.iter().map(|path| (names_of(path), true)))
        .filter(|(names, _)| !names.is_empty())
        .collect();

    Ok(Holding {
        kept: kept.into_iter().collect(),
        is_used: !used.is_empty() || uses_own_plan,
    })
}

/// The folders of the servers whose databases, files, or volumes are backed up at a storage, or copied there.
async fn server_folders(id: u64) -> laravel::Result<Vec<String>> {
    let servers: Vec<u64> = BackupPlan::query()
        .filter(BackupPlan::backup_destination_id.eq(id) | BackupPlan::copy_destination_id.eq(id))
        .pluck(BackupPlan::compute_node_id)
        .await?;
    let names: Vec<String> = ComputeNode::query()
        .filter(ComputeNode::id.is_in(servers))
        .pluck(ComputeNode::name)
        .await?;

    Ok(names.iter().map(|name| file_name(name)).collect())
}

/// How two places lie to each other, with the addresses of their computers looked up where their names differ.
pub async fn alignment_of(one: &Place, other: &Place) -> Option<Alignment> {
    let addresses = addresses_of(one, [other].into_iter()).await;
    let shares = |one: &str, other: &str| shares_address(&addresses, one, other);

    if !one.shares_host(other, |one, other| shares(one, other) == Some(true)) {
        return None;
    }

    one.alignment(other, shares)
}

pub async fn known_same_host(one: &Place, other: &Place) -> bool {
    let addresses = addresses_of(one, [other].into_iter()).await;

    one.is_known_same_host(other, |one, other| shares_address(&addresses, one, other))
}

/// Whether two computers share an address, or `None` when one of them couldn't be looked up.
fn shares_address(addresses: &BTreeMap<String, Option<BTreeSet<IpAddr>>>, one: &str, other: &str) -> Option<bool> {
    match (addresses.get(one), addresses.get(other)) {
        (Some(Some(one)), Some(Some(other))) => Some(!one.is_disjoint(other)),
        _ => None,
    }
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
        let mut stored = names.clone();
        if let Some(name) = stored.last_mut() {
            *name = backup_name(name).to_owned();
        }

        self.is_everything
            || is_named_like_one(path)
            || self
                .kept
                .iter()
                .any(|kept| kept.holds(&names) || (kept.is_file && kept.holds(&stored)))
    }

    /// Whether a backup may be inside this folder.
    pub fn are_below(&self, path: &StoragePath) -> bool {
        let names = self.names_of(path);

        self.is_everything || self.kept.iter().any(|kept| kept.is_below(&names))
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
        let contains = || names.is_empty() || path.windows(names.len()).any(|part| part == names);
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

    let name = backup_name(name);

    match folder.eq_ignore_ascii_case(SELF_BACKUP_FOLDER) {
        true => is_self_backup(name),
        false => is_dump(folder, name) || is_archive(folder, name),
    }
}

/// The name that Layer8 gave a backup, from the name of one of its files at a storage.
fn backup_name(name: &str) -> &str {
    ADDED_ENDINGS
        .iter()
        .fold(name, |name, ending| name.strip_suffix(ending).unwrap_or(name))
}
