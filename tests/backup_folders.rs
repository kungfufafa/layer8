//! What a storage hides as backups, compared with where the folders of every storage really are. A small world
//! of two servers, an S3 service, and a Google account is reached by storages of every kind, with settings and
//! folders spelled in every way that leads to the same place, by other names of the same server, and through
//! something that keeps names or changes them on the way. A plan backs up the files of a server at one storage and
//! copies them to the other server. Each storage is looked through for the backups of all of them.

use app::actions::{backup_folders, start_folder};
use app::models::{
    Access, Backup, BackupCopy, BackupDestination, BackupFile, BackupFiles, BackupPlace, BackupPlan, BackupSource,
    BackupStatus, ComputeCategory, ComputeNode, DataStore, DestinationKind, Frequency,
};
use app::support::rclone::StoragePath;
use laravel::crypt;
use laravel::model::create;
use laravel::testing::prelude::*;

/// The name of a backup of Layer8 itself, which Layer8 keeps in a folder `layer8` below the folder of a storage.
const OWN_BACKUP: &str = "layer8-20261227T020000Z-0123456789ab-k3x9q2.sqlite.gz";

/// What a backup is called at a storage: as it is, encrypted by rclone crypt, still on its way, and its key.
const STORED: [&str; 5] = ["", ".bin", ".partial", ".partial.bin", ".key"];

/// The server whose files are backed up, which names the folder of its backups at a storage.
const SERVER: &str = "vps-1";

/// The keys that the two servers are pinned to, of the same type.
const KEY_A: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAaWInRmUC8VNAeWBlP7NsAoYLyWBR8zserverA";
const KEY_B: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBbXJoSnVD9WOBfXCmQ8OtBpZMzXCS9zserverB";

/// A way to reach one tree of folders, and where its folders really start in that tree.
struct Setting {
    kind: DestinationKind,
    config: &'static str,
    /// The computer or account, which every spelling of it shares.
    machine: &'static str,
    /// What it talks to there, such as SSH on port 22, and the tree of folders that this reaches. Where something
    /// changes names on the way, the tree is what is seen through it.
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
    /// The key that a server reached over SSH is pinned to.
    key: Option<&'static str>,
    changes: Option<Changes>,
    /// Whether a plan, a copy, or Layer8's own schedule uses it.
    is_used: bool,
}

/// Where something that changes names on the way keeps its files, in the tree below it.
struct Changes {
    tree: &'static str,
    folder: &'static [&'static str],
    /// The folder by the names that the settings give it.
    named: &'static [&'static str],
    /// Where that folder starts as far as the settings tell.
    start: &'static str,
}

const PLAIN: Setting = Setting {
    kind: DestinationKind::Other,
    config: "",
    machine: "",
    service: "",
    tree: "",
    home: &[],
    root: &[],
    prefix: &[],
    start: None,
    folders: &[],
    key: None,
    changes: None,
    is_used: false,
};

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
        folders: SERVER_FOLDERS,
        ..PLAIN
    },
    Setting {
        kind: DestinationKind::Sftp,
        config: "[fil]\ntype = sftp\nhost = 127.0.0.1\nport = 22\nuser = layer8\n",
        machine: "a",
        service: "sftp:22",
        tree: "a",
        home: HOME,
        folders: SERVER_FOLDERS,
        ..PLAIN
    },
    Setting {
        config: "[fil]\ntype = sftp\nhost = LOCALHOST.\nuser = layer8\n",
        machine: "a",
        service: "sftp:22",
        tree: "a",
        home: HOME,
        folders: SERVER_FOLDERS,
        ..PLAIN
    },
    Setting {
        config: "[fil]\ntype = alias\nremote = server:\n\n[server]\ntype = sftp\nhost = ::1\nuser = layer8\n",
        machine: "a",
        service: "sftp:22",
        tree: "a",
        home: HOME,
        folders: SERVER_FOLDERS,
        ..PLAIN
    },
    Setting {
        config: "[fil]\ntype = alias\nremote = server:/home/layer8\n\n[server]\ntype = sftp\nhost = localhost\nuser = layer8\n",
        machine: "a",
        service: "sftp:22",
        tree: "a",
        home: HOME,
        root: HOME,
        prefix: HOME,
        start: Some("/"),
        folders: &["", "kantor"],
        ..PLAIN
    },
    // Hashes are kept beside the files, whose names stay as they are...
    Setting {
        config: "[fil]\ntype = hasher\nremote = server:kantor\n\n[server]\ntype = sftp\nhost = localhost\nuser = layer8\n",
        machine: "a",
        service: "sftp:22",
        tree: "a",
        home: &["home", "layer8", "kantor"],
        root: &["home", "layer8", "kantor"],
        prefix: &["kantor"],
        start: Some("home/layer8"),
        folders: &["", "arsip"],
        ..PLAIN
    },
    Setting {
        kind: DestinationKind::Sftp,
        config: "[fil]\ntype = sftp\nhost = localhost\nuser = arsip\n",
        machine: "a",
        service: "sftp:22",
        tree: "a",
        home: &["home", "arsip"],
        folders: &["", "kantor", "/home/layer8"],
        ..PLAIN
    },
    // The same server by its public address, pinned to its key, which tells it from the other server...
    Setting {
        kind: DestinationKind::Sftp,
        config: "[fil]\ntype = sftp\nhost = 192.0.2.10\nuser = layer8\nhost_keys = ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAaWInRmUC8VNAeWBlP7NsAoYLyWBR8zserverA\n",
        machine: "a",
        service: "sftp:22",
        tree: "a",
        home: HOME,
        folders: &["", "kantor"],
        key: Some(KEY_A),
        ..PLAIN
    },
    Setting {
        kind: DestinationKind::Sftp,
        config: "[fil]\ntype = sftp\nhost = localhost\nuser = layer8\nhost_keys = ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAaWInRmUC8VNAeWBlP7NsAoYLyWBR8zserverA\n",
        machine: "a",
        service: "sftp:22",
        tree: "a",
        home: HOME,
        folders: &["kantor", "rahasia/polos"],
        key: Some(KEY_A),
        is_used: true,
        ..PLAIN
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
        folders: &["", "kantor", "/kantor"],
        ..PLAIN
    },
    Setting {
        config: "[fil]\ntype = local\n",
        machine: "a",
        service: "local",
        tree: "a",
        start: Some("/"),
        folders: &["/home/layer8/kantor", "/srv"],
        ..PLAIN
    },
    // Encrypted names, of a folder that also holds plain backups of another storage, and of one that doesn't...
    Setting {
        config: "[fil]\ntype = crypt\nremote = server:rahasia\npassword = sandi-pertama\n\n[server]\ntype = sftp\nhost = localhost\nuser = layer8\n",
        machine: "a",
        service: "sftp:22",
        tree: "a-crypt-rahasia",
        start: Some("/"),
        folders: &["", "kantor"],
        changes: Some(Changes {
            tree: "a",
            folder: &["home", "layer8", "rahasia"],
            named: &["rahasia"],
            start: "home/layer8",
        }),
        is_used: true,
        ..PLAIN
    },
    Setting {
        config: "[fil]\ntype = crypt\nremote = server:sandi\npassword = sandi-kedua\n\n[server]\ntype = sftp\nhost = 127.0.0.1\nuser = layer8\n",
        machine: "a",
        service: "sftp:22",
        tree: "a-crypt-sandi",
        start: Some("/"),
        folders: &["", "kantor"],
        changes: Some(Changes {
            tree: "a",
            folder: &["home", "layer8", "sandi"],
            named: &["sandi"],
            start: "home/layer8",
        }),
        is_used: true,
        ..PLAIN
    },
    // A kind that `rclone` may have one day, which may change names too...
    Setting {
        config: "[fil]\ntype = sesuatu\nremote = server:baru\n\n[server]\ntype = sftp\nhost = localhost\nuser = layer8\n",
        machine: "a",
        service: "sftp:22",
        tree: "a-sesuatu",
        start: Some("/"),
        folders: &[""],
        changes: Some(Changes {
            tree: "a",
            folder: &["home", "layer8", "baru"],
            named: &["baru"],
            start: "home/layer8",
        }),
        is_used: true,
        ..PLAIN
    },
    Setting {
        kind: DestinationKind::Sftp,
        config: "[fil]\ntype = sftp\nhost = 203.0.113.7\nuser = layer8\nhost_keys = ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBbXJoSnVD9WOBfXCmQ8OtBpZMzXCS9zserverB\n",
        machine: "b",
        service: "sftp:22",
        tree: "b",
        home: HOME,
        folders: &["", "kantor", "/home/layer8/kantor"],
        key: Some(KEY_B),
        ..PLAIN
    },
    Setting {
        kind: DestinationKind::S3,
        config: "[fil]\ntype = s3\nprovider = Other\nendpoint = http://127.0.0.1:9000\n",
        machine: "a",
        service: "s3:9000",
        tree: "a-s3",
        start: Some("/"),
        folders: &["bucket", "bucket/kantor"],
        ..PLAIN
    },
    Setting {
        kind: DestinationKind::S3,
        config: "[fil]\ntype = s3\nprovider = Other\nendpoint = localhost:9000\n",
        machine: "a",
        service: "s3:9000",
        tree: "a-s3",
        start: Some("/"),
        folders: &["bucket", "bucket/kantor"],
        ..PLAIN
    },
    Setting {
        config: "[fil]\ntype = crypt\nremote = minio:bucket/rahasia\npassword = sandi-ketiga\n\n[minio]\ntype = s3\nprovider = Other\nendpoint = http://127.0.0.1:9000\n",
        machine: "a",
        service: "s3:9000",
        tree: "a-s3-crypt",
        start: Some("/"),
        folders: &[""],
        changes: Some(Changes {
            tree: "a-s3",
            folder: &["bucket", "rahasia"],
            named: &["bucket", "rahasia"],
            start: "/",
        }),
        is_used: true,
        ..PLAIN
    },
    Setting {
        kind: DestinationKind::Drive,
        config: "[fil]\ntype = drive\nscope = drive\n",
        machine: "drive",
        service: "drive",
        tree: "drive",
        start: Some("/"),
        folders: &["", "kantor"],
        ..PLAIN
    },
    Setting {
        kind: DestinationKind::Drive,
        config: "[fil]\ntype = drive\nscope = drive\nroot_folder_id = abc\n",
        machine: "drive",
        service: "drive",
        tree: "drive",
        home: &["bersama"],
        root: &["bersama"],
        start: Some("abc"),
        folders: &["", "kantor"],
        ..PLAIN
    },
    // Large files in pieces, which have other names than the file...
    Setting {
        config: "[fil]\ntype = chunker\nremote = gd:potongan\n\n[gd]\ntype = drive\nscope = drive\n",
        machine: "drive",
        service: "drive",
        tree: "drive-chunker",
        start: Some("/"),
        folders: &[""],
        changes: Some(Changes {
            tree: "drive",
            folder: &["potongan"],
            named: &["potongan"],
            start: "/",
        }),
        is_used: true,
        ..PLAIN
    },
];

/// A storage of the world, with where its folder really is.
struct Spot {
    destination: BackupDestination,
    setting: &'static Setting,
    folder: &'static str,
    /// Whether the plan of files keeps its archive here, or its second copy.
    holds_files: bool,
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

fn owned(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| name.to_string()).collect()
}

impl Spot {
    /// Where a path of this storage really is in its tree.
    fn real(&self, path: &str) -> Vec<String> {
        let base = match path.starts_with('/') {
            true => self.setting.root,
            false => self.setting.home,
        };

        [owned(base), names_of(path)].concat()
    }

    /// The folders that it keeps backups in, below its own: Layer8's, and the server's when it holds files.
    fn kept(&self) -> Vec<&'static str> {
        match self.holds_files {
            true => vec!["layer8", SERVER],
            false => vec!["layer8"],
        }
    }

    fn is_used(&self) -> bool {
        self.setting.is_used || self.holds_files
    }

    /// Where its backups are in a tree, as far as anyone can know there: where it keeps them, or, where something
    /// changes names on the way and it's used for backups, the whole folder that it keeps its files in.
    fn backups_in(&self, tree: &str) -> Vec<Vec<String>> {
        match &self.setting.changes {
            _ if self.setting.tree == tree => {
                let folder = self.real(self.folder);

                self.kept().into_iter().map(|kept| below(&folder, &[kept])).collect()
            }
            Some(changes) if changes.tree == tree && self.is_used() => vec![owned(changes.folder)],
            _ => Vec::new(),
        }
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

    /// Where its folder starts below anything that changes names, as far as the settings tell.
    fn bottom_start(&self, path: &str) -> String {
        match &self.setting.changes {
            Some(changes) => changes.start.to_owned(),
            None => self.start_of(path),
        }
    }

    /// Whether the two are on two computers for certain: a server over SSH by keys of one type that differ, and
    /// anything else by names whose addresses don't overlap, which differ in this world wherever machines do.
    fn is_apart_from(&self, other: &Spot) -> bool {
        let (mine, theirs) = (self.setting, other.setting);
        let is_ssh = |setting: &Setting| setting.service.starts_with("sftp");
        let kind_of = |key: &str| key.split(' ').next().unwrap_or_default().to_owned();

        mine.machine != theirs.machine
            && match (is_ssh(mine) && is_ssh(theirs), mine.key, theirs.key) {
                (true, Some(one), Some(two)) => kind_of(one) == kind_of(two) && one != two,
                (true, _, _) => false,
                _ => true,
            }
    }

    /// Whether the settings alone tell for certain how the two places lie to each other: on two computers, or
    /// through one service from one start.
    fn is_certain_to(&self, other: &Spot) -> bool {
        self.is_apart_from(other)
            || self.setting.service == other.setting.service
                && self.bottom_start(&self.looked_through()) == other.bottom_start(other.folder)
    }

    /// A path by the names that its settings give it.
    fn named(&self, path: &str) -> Vec<String> {
        [owned(self.setting.prefix), names_of(path)].concat()
    }

    /// Where it keeps backups by the names that its settings give them, below anything that changes names.
    fn named_backups(&self) -> Vec<Vec<String>> {
        match &self.setting.changes {
            None => {
                let folder = self.named(self.folder);

                self.kept().into_iter().map(|kept| below(&folder, &[kept])).collect()
            }
            Some(changes) if self.is_used() => vec![owned(changes.named)],
            Some(_) => Vec::new(),
        }
    }

    /// Where looking through it starts, as `rclone` is told.
    fn looked_through(&self) -> String {
        start_folder(&self.destination).0
    }
}

fn below(path: &[String], names: &[&str]) -> Vec<String> {
    [path.to_vec(), owned(names)].concat()
}

/// Whether one path is at or inside the other.
fn overlap(one: &[String], other: &[String]) -> bool {
    one.starts_with(other) || other.starts_with(one)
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
            if setting.is_used {
                BackupPlace::remember(destination.id, "layer8").await?;
            }
            spots.push(Spot {
                destination,
                setting,
                folder,
                holds_files: false,
            });
        }
    }
    let first = spots
        .iter()
        .position(|spot| spot.setting.key == Some(KEY_A) && spot.setting.is_used && spot.folder == "kantor")
        .expect("a used storage at the first server");
    let second = spots
        .iter()
        .position(|spot| spot.setting.tree == "b" && spot.folder == "kantor")
        .expect("a storage at the other server");
    let (archive_folder, archive) = files_backed_up(&spots[first].destination, &spots[second].destination).await?;
    for spot in [first, second] {
        spots[spot].holds_files = true;
    }
    let mut failures = Vec::new();
    let mut checked = 0;

    for looked in spots.iter().filter(|spot| spot.setting.service != "local") {
        let hidden = backup_folders(&looked.destination, looked.setting.config).await?;
        let start = looked.real(&looked.looked_through());
        let tree = looked.setting.tree;
        let kept_here: Vec<(Vec<String>, &Spot)> = spots
            .iter()
            .flat_map(|spot| spot.backups_in(tree).into_iter().map(move |backups| (backups, spot)))
            .collect();
        // Through something that changes names, backups that aren't changed alike can't be told from anything else...
        let is_everything = looked.setting.changes.as_ref().is_some_and(|changes| {
            spots.iter().any(|spot| {
                spot.setting.tree != tree
                    && spot.is_used()
                    && spot
                        .backups_in(changes.tree)
                        .iter()
                        .any(|backups| overlap(backups, &owned(changes.folder)))
            })
        });
        let mut probes: Vec<Vec<String>> = Vec::new();
        for (backups, _) in &kept_here {
            probes.extend(
                STORED
                    .iter()
                    .map(|ending| below(backups, &[&format!("{OWN_BACKUP}{ending}")])),
            );
            probes.extend(
                STORED
                    .iter()
                    .map(|ending| below(backups, &[&archive_folder, &format!("{archive}{ending}")])),
            );
            probes.extend([
                backups.clone(),
                below(backups, &["lama", "catatan.txt"]),
                below(backups, &["6s16e3de98a7u4lr7sgk1mpsc0", "vg0mkq5ulefop6mqp54"]),
            ]);
        }
        for spot in spots.iter().filter(|spot| spot.setting.tree == tree) {
            let folder = spot.real(spot.folder);
            probes.extend([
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
            let owners: Vec<&Spot> = kept_here
                .iter()
                .filter(|(backups, _)| real.starts_with(backups))
                .map(|(_, spot)| *spot)
                .collect();
            let is_backup = is_everything || !owners.is_empty();
            let is_hidden = hidden.hold(&path);
            let shown = || {
                format!(
                    "{} through {:?} at {:?}",
                    looked.destination.name, looked.setting.config, looked.folder
                )
            };
            checked += 1;

            if is_backup && !is_hidden {
                failures.push(format!("{} shows {inside:?}", shown()));
            }
            // Every folder that a backup is in says so where the storages line up for certain, so that one that
            // only holds backups isn't shown either...
            let is_known = is_everything || owners.iter().any(|owner| looked.is_certain_to(owner));
            for depth in 1..inside.len() {
                let folder = StoragePath::parse(&inside[..depth].join("/")).expect("a folder in the storage");
                if is_known && !hidden.hold(&folder) && !hidden.are_below(&folder) {
                    failures.push(format!("{} doesn't know backups below {:?}", shown(), &inside[..depth]));
                }
            }
            // Only where two storages can't be lined up for certain may more be hidden, and then only what ends in
            // the folder of backups of one of them...
            let view: Vec<String> = [looked.named(&looked.looked_through()), inside.to_vec()].concat();
            let may_be_hidden = match looked.setting.changes {
                None => spots.iter().any(|spot| {
                    let is_in_it = |kept: &Vec<String>| {
                        view.windows(kept.len()).any(|part| part == kept.as_slice())
                            || (1..kept.len().saturating_sub(1)).any(|cut| view.starts_with(&kept[cut..]))
                    };

                    !looked.is_certain_to(spot) && spot.named_backups().iter().any(is_in_it)
                }),
                // Through a change of names, where backups that aren't changed alike may be anywhere below...
                Some(_) => spots
                    .iter()
                    .any(|spot| spot.setting.tree != tree && spot.is_used() && !looked.is_certain_to(spot)),
            };
            if is_hidden && !is_backup && !may_be_hidden {
                failures.push(format!("{} hides {inside:?}", shown()));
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

/// A plan that backs up the files of a server at one storage and copies them to another, with an archive that it
/// kept at both. The folder of the archive in the folder of the server, and its name.
async fn files_backed_up(first: &BackupDestination, second: &BackupDestination) -> laravel::Result<(String, String)> {
    let server = create!(ComputeNode {
        name: SERVER,
        category: ComputeCategory::Host
    })
    .await?;
    let store = create!(DataStore {
        name: "/srv/app (vps-1)",
        kind: "files"
    })
    .await?;
    let source = BackupSource::Paths {
        paths: vec!["/srv/app".to_owned()],
        leave_out: Vec::new(),
    };
    let plan = create!(BackupPlan {
        data_store_id: store.id,
        compute_node_id: server.id,
        backup_destination_id: first.id,
        copy_destination_id: second.id,
        source: source,
        frequency: Frequency::Daily,
        hour: 2,
        timezone: "Asia/Jakarta",
        keep_days: 7,
    })
    .await?;
    let folder = format!("srv-app-vps-1-{}", store.id);
    let name = "srv-app-vps-1-2026-12-27-020000.tar.gz".to_owned();
    let backup = create!(Backup {
        backup_plan_id: plan.id,
        backup_destination_id: first.id,
        status: BackupStatus::Succeeded,
        files: BackupFiles(vec![BackupFile::Archive {
            path: format!("{SERVER}/{folder}/{name}"),
            size: 2048,
            entries: 12,
            remark: None,
        }]),
        started_at: laravel::now().timestamp(),
    })
    .await?;
    BackupCopy::of_backup(&backup, second.id).await?;

    Ok((folder, name))
}
