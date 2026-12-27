//! What a storage hides as backups, compared with where the folders of every storage really are. A small world
//! of two servers, an S3 service, and a Google account is reached by storages of every kind, with settings and
//! folders spelled in every way that leads to the same place, and each storage is looked through for the backups
//! of all of them.

use app::actions::{backup_folders, start_folder};
use app::models::{Access, BackupDestination, DestinationKind};
use app::support::rclone::StoragePath;
use laravel::crypt;
use laravel::model::create;
use laravel::testing::prelude::*;

/// The name of a backup of Layer8 itself, which Layer8 keeps in a folder `layer8` below the folder of a storage.
const OWN_BACKUP: &str = "layer8-20261227T020000Z-0123456789ab-k3x9q2.sqlite.gz";

/// What a backup is called at a storage: as it is, encrypted by rclone crypt, still on its way, and its key.
const STORED: [&str; 5] = ["", ".bin", ".partial", ".partial.bin", ".key"];

/// A way to reach one tree of folders, and where its folders really start in that tree.
struct Setting {
    kind: DestinationKind,
    config: &'static str,
    /// The computer or account, which every spelling of it shares.
    machine: &'static str,
    /// What it talks to there, such as SSH on port 22, and the tree of folders that this reaches.
    service: &'static str,
    tree: &'static str,
    /// Where a folder that doesn't start with `/` starts.
    home: &'static [&'static str],
    /// Where a folder that starts with `/` starts, which a server that locks a login in its home puts there.
    root: &'static [&'static str],
    /// The names that the settings put before every folder, such as the path of an alias.
    prefix: &'static [&'static str],
    /// Where every folder starts as far as the settings tell, when that doesn't depend on the folder: `/` for the
    /// root, or the id of a folder.
    start: Option<&'static str>,
    folders: &'static [&'static str],
}

const SERVER_FOLDERS: &[&str] = &["", "kantor", "./kantor/", "x/../kantor", "/home/layer8/kantor", "/"];

const HOME: &[&str] = &["home", "layer8"];

const SETTINGS: &[Setting] = &[
    Setting {
        kind: DestinationKind::Sftp,
        config: "[fil]\ntype = sftp\nhost = localhost\nuser = layer8\n",
        machine: "a",
        service: "sftp:22",
        tree: "a",
        home: HOME,
        root: &[],
        prefix: &[],
        start: None,
        folders: SERVER_FOLDERS,
    },
    Setting {
        kind: DestinationKind::Sftp,
        config: "[fil]\ntype = sftp\nhost = 127.0.0.1\nport = 22\nuser = layer8\n",
        machine: "a",
        service: "sftp:22",
        tree: "a",
        home: HOME,
        root: &[],
        prefix: &[],
        start: None,
        folders: SERVER_FOLDERS,
    },
    Setting {
        kind: DestinationKind::Other,
        config: "[fil]\ntype = sftp\nhost = LOCALHOST.\nuser = layer8\n",
        machine: "a",
        service: "sftp:22",
        tree: "a",
        home: HOME,
        root: &[],
        prefix: &[],
        start: None,
        folders: SERVER_FOLDERS,
    },
    Setting {
        kind: DestinationKind::Other,
        config: "[fil]\ntype = alias\nremote = server:\n\n[server]\ntype = sftp\nhost = ::1\nuser = layer8\n",
        machine: "a",
        service: "sftp:22",
        tree: "a",
        home: HOME,
        root: &[],
        prefix: &[],
        start: None,
        folders: SERVER_FOLDERS,
    },
    Setting {
        kind: DestinationKind::Other,
        config: "[fil]\ntype = alias\nremote = server:/home/layer8\n\n[server]\ntype = sftp\nhost = localhost\nuser = layer8\n",
        machine: "a",
        service: "sftp:22",
        tree: "a",
        home: HOME,
        root: HOME,
        prefix: HOME,
        start: Some("/"),
        folders: &["", "kantor"],
    },
    Setting {
        kind: DestinationKind::Sftp,
        config: "[fil]\ntype = sftp\nhost = localhost\nuser = arsip\n",
        machine: "a",
        service: "sftp:22",
        tree: "a",
        home: &["home", "arsip"],
        root: &[],
        prefix: &[],
        start: None,
        folders: &["", "kantor", "/home/layer8"],
    },
    // A login on FTP is locked in its home, where `/` starts...
    Setting {
        kind: DestinationKind::Ftp,
        config: "[fil]\ntype = ftp\nhost = localhost\nuser = layer8\n",
        machine: "a",
        service: "ftp:21",
        tree: "a",
        home: HOME,
        root: HOME,
        prefix: &[],
        start: None,
        folders: &["", "kantor", "/kantor"],
    },
    Setting {
        kind: DestinationKind::Other,
        config: "[fil]\ntype = local\n",
        machine: "a",
        service: "local",
        tree: "a",
        home: &[],
        root: &[],
        prefix: &[],
        start: Some("/"),
        folders: &["/home/layer8/kantor", "/srv"],
    },
    Setting {
        kind: DestinationKind::Sftp,
        config: "[fil]\ntype = sftp\nhost = 203.0.113.7\nuser = layer8\n",
        machine: "b",
        service: "sftp:22",
        tree: "b",
        home: HOME,
        root: &[],
        prefix: &[],
        start: None,
        folders: &["", "kantor", "/home/layer8/kantor"],
    },
    Setting {
        kind: DestinationKind::S3,
        config: "[fil]\ntype = s3\nprovider = Other\nendpoint = http://127.0.0.1:9000\n",
        machine: "a",
        service: "s3:9000",
        tree: "a-s3",
        home: &[],
        root: &[],
        prefix: &[],
        start: Some("/"),
        folders: &["bucket", "bucket/kantor"],
    },
    Setting {
        kind: DestinationKind::S3,
        config: "[fil]\ntype = s3\nprovider = Other\nendpoint = localhost:9000\n",
        machine: "a",
        service: "s3:9000",
        tree: "a-s3",
        home: &[],
        root: &[],
        prefix: &[],
        start: Some("/"),
        folders: &["bucket", "bucket/kantor"],
    },
    Setting {
        kind: DestinationKind::Drive,
        config: "[fil]\ntype = drive\nscope = drive\n",
        machine: "drive",
        service: "drive",
        tree: "drive",
        home: &[],
        root: &[],
        prefix: &[],
        start: Some("/"),
        folders: &["", "kantor"],
    },
    Setting {
        kind: DestinationKind::Drive,
        config: "[fil]\ntype = drive\nscope = drive\nroot_folder_id = abc\n",
        machine: "drive",
        service: "drive",
        tree: "drive",
        home: &["bersama"],
        root: &["bersama"],
        prefix: &[],
        start: Some("abc"),
        folders: &["", "kantor"],
    },
];

/// A storage of the world, with where its folder really is.
struct Spot {
    destination: BackupDestination,
    setting: &'static Setting,
    folder: &'static str,
}

/// The names of a path, the way that `rclone` goes there.
fn names_of(path: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." => {
                names.pop();
            }
            name => names.push(name.to_owned()),
        }
    }

    names
}

impl Spot {
    /// Where a path of this storage really is in its tree.
    fn real(&self, path: &str) -> Vec<String> {
        let base = match path.starts_with('/') {
            true => self.setting.root,
            false => self.setting.home,
        };

        base.iter().map(|name| name.to_string()).chain(names_of(path)).collect()
    }

    fn backups(&self) -> Vec<String> {
        [self.real(self.folder), vec!["layer8".to_owned()]].concat()
    }

    /// Where a path starts as far as its settings tell, which they can't for a server that locks a login in its
    /// home.
    fn start_of(&self, path: &str) -> String {
        match (self.setting.start, path.starts_with('/')) {
            (Some(start), _) => start.to_owned(),
            (None, true) => "/".to_owned(),
            (None, false) => self.setting.home.join("/"),
        }
    }

    /// Whether the settings alone tell for certain how the two places lie to each other: on two computers, or
    /// through one service from one start.
    fn is_certain_to(&self, other: &Spot) -> bool {
        self.setting.machine != other.setting.machine
            || self.setting.service == other.setting.service
                && self.start_of(&self.looked_through()) == other.start_of(other.folder)
    }

    /// A path by the names that its settings give it.
    fn named(&self, path: &str) -> Vec<String> {
        let prefix = self.setting.prefix.iter().map(|name| name.to_string());

        prefix.chain(names_of(path)).collect()
    }

    /// Where looking through it starts, as `rclone` is told.
    fn looked_through(&self) -> String {
        start_folder(&self.destination).0
    }
}

#[laravel::test]
async fn a_backup_is_hidden_through_every_storage_that_reaches_it_and_nothing_else_is(
    _app: Application,
) -> laravel::Result<()> {
    let mut spots = Vec::new();
    for setting in SETTINGS {
        for folder in setting.folders {
            let destination = create!(BackupDestination {
                name: format!("{} {}", spots.len(), folder),
                kind: setting.kind,
                config: crypt::encrypt_string(setting.config)?,
                folder: folder.trim_end_matches('/'),
                access: Access::AllFiles,
                checked_at: laravel::now().timestamp(),
            })
            .await?;
            spots.push(Spot {
                destination,
                setting,
                folder,
            });
        }
    }
    let mut failures = Vec::new();
    let mut checked = 0;

    for looked in spots.iter().filter(|spot| spot.setting.service != "local") {
        let hidden = backup_folders(&looked.destination, looked.setting.config).await?;
        let start = looked.real(&looked.looked_through());
        let same_tree: Vec<&Spot> = spots
            .iter()
            .filter(|spot| spot.setting.tree == looked.setting.tree)
            .collect();
        let below = |path: &[String], names: &[&str]| -> Vec<String> {
            [path.to_vec(), names.iter().map(|name| name.to_string()).collect()].concat()
        };
        let mut probes: Vec<Vec<String>> = Vec::new();
        for spot in &same_tree {
            let folder = spot.real(spot.folder);
            let backups = spot.backups();
            probes.extend(
                STORED
                    .iter()
                    .map(|ending| below(&backups, &[&format!("{OWN_BACKUP}{ending}")])),
            );
            probes.extend([
                backups.clone(),
                below(&backups, &["lama", "catatan.txt"]),
                below(&folder, &["catatan.txt"]),
                folder.clone(),
                folder[..folder.len().saturating_sub(1)].to_vec(),
            ]);
        }
        for decoy in [
            &["lain", "layer8", "catatan.txt"][..],
            &["lain", "layer8", "catatan.txt.bin"],
            &["layer8"],
            &["kantor", "catatan.txt"],
            &["kantor", "catatan.txt.key"],
            &["kantor", &format!("{OWN_BACKUP}.bin")],
        ] {
            probes.push(below(&start, decoy));
        }

        for real in probes {
            let Some(inside) = real.strip_prefix(start.as_slice()).filter(|inside| !inside.is_empty()) else {
                continue;
            };
            let path = StoragePath::parse(&inside.join("/")).expect("a path in the storage");
            let is_backup = same_tree.iter().any(|spot| real.starts_with(&spot.backups()));
            let is_hidden = hidden.hold(&path);
            checked += 1;

            if is_backup && !is_hidden {
                failures.push(format!(
                    "{} through {:?} at {:?} shows {inside:?}",
                    looked.destination.name, looked.setting.config, looked.folder
                ));
            }
            // Only where two storages can't be lined up for certain may more be hidden, and then only what ends in
            // the folder of backups of one of them...
            let view: Vec<String> = [looked.named(&looked.looked_through()), inside.to_vec()].concat();
            let may_be_hidden = spots.iter().any(|spot| {
                let kept: Vec<String> = [spot.named(spot.folder), vec!["layer8".to_owned()]].concat();
                let is_in_it = view.windows(kept.len()).any(|part| part == kept.as_slice())
                    || (1..kept.len().saturating_sub(1)).any(|cut| view.starts_with(&kept[cut..]));

                !looked.is_certain_to(spot) && is_in_it
            });
            if is_hidden && !is_backup && !may_be_hidden {
                failures.push(format!(
                    "{} through {:?} at {:?} hides {inside:?}",
                    looked.destination.name, looked.setting.config, looked.folder
                ));
            }
        }
    }

    assert!(checked > 1000, "only {checked} paths were checked");
    assert!(
        failures.is_empty(),
        "{} of {checked}:\n{}",
        failures.len(),
        failures.join("\n")
    );

    Ok(())
}
