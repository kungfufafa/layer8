//! Installs the `rclone` that Layer8 runs into its own storage folder, so that nobody has to do it by hand.

use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

use flate2::read::DeflateDecoder;
use laravel::cache::{self, Lock};
use laravel::http::client;
use laravel::lang;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::Builder;

use crate::jobs::InstallRclone;
use crate::support::rclone::{configured_path, installed_path, version_of};

const VERSION: &str = "v1.76.1";

/// The archive for every system and processor that Layer8 installs on, with its SHA-256 as `rclone` published
/// it at downloads.rclone.org and on GitHub.
const ARCHIVES: [(&str, &str, &str, &str); 6] = [
    (
        "linux",
        "x86_64",
        "linux-amd64",
        "76e009a1d5d9325eeec3f9e0f6140c48f7b06a8cc66cec4d8ce8f1024ffa6c31",
    ),
    (
        "linux",
        "aarch64",
        "linux-arm64",
        "3eef4b7ed3f71f9d8c37ab63939caafb35f61441819bb91c53b4ce5c1181c698",
    ),
    (
        "macos",
        "x86_64",
        "osx-amd64",
        "e87e6578a46f1f4fc6c47f06cc998b738c6ef4499ead8409f1a85fef63386213",
    ),
    (
        "macos",
        "aarch64",
        "osx-arm64",
        "f8a11796fca19cf93e8f2ea9975c63ce976b48975af3f3ccf734441479eac292",
    ),
    (
        "windows",
        "x86_64",
        "windows-amd64",
        "dd427474e0cdb8bf1461c742340c893f153ec7bede92e5c1c80659248ec1dfa8",
    ),
    (
        "windows",
        "aarch64",
        "windows-arm64",
        "66b5f01604aa913284689a6b0c1111523c4d8317d47650232cf995a9fe50f805",
    ),
];

/// What is left of an installation that was interrupted.
const PARTIAL: &str = ".partial-";

/// Where the page finds how the installation that an admin started is going.
const INSTALLATION: &str = "rclone-installation";

/// Where the failure hook of an installation on the queue finds the owner of its lock.
const QUEUED_OWNER: &str = "rclone-installation-owner";

const LOCK: &str = "install-rclone";

/// How the installation that an admin started is going, until it is done.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Installation {
    /// It waits for a queue worker to take it.
    Queued,
    Running,
    Failed {
        failure: String,
    },
}

/// Installs `rclone` on the queue, because the download can take longer than a request may. Nothing more is
/// started while one runs.
pub async fn start_rclone_installation() -> laravel::Result<()> {
    if let Some(Installation::Queued | Installation::Running) = rclone_installation().await? {
        return Ok(());
    }

    // A worker that never takes the job leaves the page waiting no longer than this...
    cache::put(INSTALLATION, Installation::Queued, 15.minutes()).await?;
    InstallRclone.dispatch().await?;

    Ok(())
}

pub async fn rclone_installation() -> laravel::Result<Option<Installation>> {
    cache::get(INSTALLATION).await
}

/// Installs, and leaves why that failed for the page to tell.
pub async fn finish_rclone_installation() -> laravel::Result<()> {
    cache::put(INSTALLATION, Installation::Running, 15.minutes()).await?;

    match install_holding(queued_installation_lock().await?).await? {
        Ok(_) => {
            cache::forget(INSTALLATION).await?;
        }
        Err(failure) => fail_rclone_installation(failure).await?,
    }

    Ok(())
}

async fn fail_rclone_installation(failure: String) -> laravel::Result<()> {
    cache::put(INSTALLATION, Installation::Failed { failure }, 1.hours()).await
}

/// Ends an installation whose worker stopped in the middle of it, such as when it was killed, so that it can be
/// tried again at once, as the page then says. Only the lock of that worker is freed, because `rclone:install`
/// may hold it on the command line meanwhile.
pub async fn stop_rclone_installation() -> laravel::Result<()> {
    if let Some(owner) = cache::pull::<String>(QUEUED_OWNER).await? {
        cache::restore_lock(LOCK, &owner)?.release().await?;
    }

    fail_rclone_installation(lang::get!(
        "The installation stopped. The log of the queue worker tells why, and it can be tried again."
    ))
    .await
}

/// Held while `rclone` is installed, from the page or from the command line.
pub fn installation_lock() -> laravel::Result<Lock> {
    cache::lock(LOCK, 10.minutes())
}

/// The lock of an installation on the queue, whose owner is kept for its failure hook.
pub async fn queued_installation_lock() -> laravel::Result<Lock> {
    let lock = installation_lock()?;
    cache::put(QUEUED_OWNER, lock.owner(), 15.minutes()).await?;

    Ok(lock)
}

/// Installs the pinned version of `rclone` unless it's there already, and returns what it says about itself.
/// A crash leaves the copy that was there before.
pub async fn install_rclone() -> laravel::Result<Result<String, String>> {
    install_holding(installation_lock()?).await
}

async fn install_holding(lock: Lock) -> laravel::Result<Result<String, String>> {
    let installing = lock.get(async || Ok(install().await)).await?;

    Ok(installing.unwrap_or_else(|| Err(lang::get!("rclone is being installed already."))))
}

async fn install() -> Result<String, String> {
    // Layer8 would go on running the one that RCLONE_PATH names, whatever is installed...
    if let Some(path) = configured_path()
        && version_of(&path).await.is_none()
    {
        return Err(lang::get!(
            "RCLONE_PATH is :path, where no rclone runs. Point RCLONE_PATH at an rclone that runs, or remove it, and Layer8 installs its own.",
            path = path
        ));
    }

    let target = installed_path();
    let program = target.display().to_string();

    if let Some(version) = version_of(&program).await.filter(|version| version.ends_with(VERSION)) {
        return Ok(version);
    }

    let (platform, sum) = archive()?;
    let url = format!("https://downloads.rclone.org/{VERSION}/rclone-{VERSION}-{platform}.zip");
    let download = client::get(&url)
        .timeout(5.minutes())
        .ensure_successful()
        .await
        .map_err(|error| {
            tracing::warn!(%error, %url, "rclone couldn't be downloaded");
            lang::get!("rclone couldn't be downloaded from downloads.rclone.org. Make sure this server can reach it, then try again.")
        })?;
    let archive = download.bytes();

    if hex(&Sha256::digest(archive)) != sum {
        return Err(lang::get!(
            "The download isn't what rclone published, so nothing was installed."
        ));
    }

    let name = format!("rclone-{VERSION}-{platform}/rclone{}", std::env::consts::EXE_SUFFIX);
    let binary = unzip(archive, &name).ok_or_else(|| lang::get!("rclone couldn't be unpacked."))?;
    place_rclone(&target, &binary)?;

    version_of(&program)
        .await
        .ok_or_else(|| lang::get!("rclone was installed, but it doesn't run on this computer."))
}

/// The archive for this computer and its SHA-256.
fn archive() -> Result<(&'static str, &'static str), String> {
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);

    ARCHIVES
        .iter()
        .find(|archive| archive.0 == os && archive.1 == arch)
        .map(|archive| (archive.2, archive.3))
        .ok_or_else(|| {
            lang::get!(
                "Layer8 can't install rclone on :os :arch. Install it, and set RCLONE_PATH to it.",
                os = os,
                arch = arch
            )
        })
}

/// Puts the program where Layer8 runs it from, or says in words what is in the way and what to do about it.
pub fn place_rclone(target: &Path, binary: &[u8]) -> Result<(), String> {
    let folder = target.parent().unwrap_or(Path::new("."));

    place(target, binary).map_err(|error| {
        tracing::warn!(%error, folder = %folder.display(), "rclone couldn't be written");
        let folder = folder.display().to_string();

        match error.kind() {
            // Windows doesn't let a program be replaced while it runs...
            io::ErrorKind::PermissionDenied if cfg!(windows) && target.exists() => lang::get!(
                "rclone at :folder couldn't be replaced. It may be running right now, such as for a backup, or the user that runs Layer8 may not write there. Try again once nothing runs it, or install rclone yourself and set RCLONE_PATH to it.",
                folder = folder
            ),
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => lang::get!(
                "Layer8 may not write to :folder. Make sure the user that runs Layer8 may write there, or install rclone yourself and set RCLONE_PATH to it.",
                folder = folder
            ),
            io::ErrorKind::StorageFull => lang::get!(
                "There's no space left at :folder. Make sure some is free, then try again.",
                folder = folder
            ),
            _ => lang::get!(
                "rclone couldn't be saved in :folder. Make sure that folder can be made and written to, or install rclone yourself and set RCLONE_PATH to it.",
                folder = folder
            ),
        }
    })
}

/// Writes the program next to where it goes and then moves it there, which replaces the old copy at once.
fn place(target: &Path, binary: &[u8]) -> io::Result<()> {
    let folder = target.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;

    for entry in fs::read_dir(folder)?.flatten() {
        if entry.file_name().to_string_lossy().starts_with(PARTIAL) {
            fs::remove_file(entry.path())?;
        }
    }

    let mut file = Builder::new().prefix(PARTIAL).tempfile_in(folder)?;
    file.write_all(binary)?;
    file.as_file().sync_all()?;
    make_runnable(file.as_file())?;
    file.persist(target)?;

    Ok(())
}

#[cfg(unix)]
fn make_runnable(file: &fs::File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    file.set_permissions(fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_runnable(_: &fs::File) -> io::Result<()> {
    Ok(())
}

/// Reads one file out of a zip archive the way that `rclone` packs them: stored or deflated, without encryption,
/// and small enough for sizes of four bytes.
fn unzip(archive: &[u8], name: &str) -> Option<Vec<u8>> {
    let number = |at: usize, size: usize| -> Option<usize> {
        let bytes = archive.get(at..at.checked_add(size)?)?;

        Some(
            bytes
                .iter()
                .rev()
                .fold(0, |number, byte| number << 8 | usize::from(*byte)),
        )
    };
    let end = (0..archive.len().saturating_sub(21))
        .rev()
        .find(|&at| number(at, 4) == Some(0x0605_4b50))?;
    let mut entry = number(end + 16, 4)?;

    for _ in 0..number(end + 10, 2)? {
        if number(entry, 4)? != 0x0201_4b50 {
            return None;
        }

        let name_length = number(entry + 28, 2)?;

        if archive.get(entry + 46..entry + 46 + name_length)? == name.as_bytes() {
            let local = number(entry + 42, 4)?;
            let start = local + 30 + number(local + 26, 2)? + number(local + 28, 2)?;
            let data = archive.get(start..start + number(entry + 20, 4)?)?;

            return match number(entry + 10, 2)? {
                0 => Some(data.to_vec()),
                8 => {
                    let mut binary = Vec::new();
                    DeflateDecoder::new(data).read_to_end(&mut binary).ok()?;
                    Some(binary)
                }
                _ => None,
            };
        }

        entry += 46 + name_length + number(entry + 30, 2)? + number(entry + 32, 2)?;
    }

    None
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
