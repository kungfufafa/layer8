//! Keeps files at other places with the `rclone` program, which knows dozens of them.

mod files;
mod place;
mod transfer;

use std::collections::BTreeMap;
use std::env::{self, consts};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{fs, io};

use laravel::lang;
use laravel::prelude::*;
use laravel::process::{Process, ProcessResult, ProcessTimedOut};
use serde::Deserialize;
use tempfile::{NamedTempFile, TempDir};

use crate::config::services::Rclone;
use crate::models::CryptKey;
use crate::support::ssh::private_file;

pub use files::{Failure, FileEntry, Found, StoragePath, too_large};
pub use place::{Alignment, Host, Place, names_of};
pub use transfer::{Copying, Pair, Said, Side, Stats};

/// The options of `rclone`, as the environment variables that it reads them from.
const OPTIONS: [(&str, &str); 7] = [
    ("RCLONE_ASK_PASSWORD", "false"),
    ("RCLONE_RETRIES", "2"),
    ("RCLONE_LOW_LEVEL_RETRIES", "5"),
    ("RCLONE_CONTIMEOUT", "20s"),
    ("RCLONE_TIMEOUT", "5m"),
    ("RCLONE_LOG_LEVEL", "ERROR"),
    // Leaves room for files up to 160 GB at S3, where nothing can have more than 10,000 parts...
    ("RCLONE_S3_CHUNK_SIZE", "16M"),
];

/// Remembers how a server identified itself. Only when it is first connected and nothing is remembered yet,
/// because `rclone` would also accept and remember another kind of key later.
const REMEMBER_HOST: (&str, &str) = ("RCLONE_SFTP_PIN_HOST_KEY", "true");

/// How long a whole check may take. One worker runs every check and every backup one after another, so a place
/// that swallows what it is sent mustn't hold the others up for minutes.
const CHECK_LIMIT: Duration = Duration::from_secs(30);

/// The options of a check, which gives up sooner than a backup does.
const CHECK_OPTIONS: [(&str, &str); 4] = [
    ("RCLONE_CONTIMEOUT", "10s"),
    ("RCLONE_TIMEOUT", "15s"),
    ("RCLONE_RETRIES", "1"),
    ("RCLONE_LOW_LEVEL_RETRIES", "1"),
];

/// Deletes the file of a check for good, rather than leaving one in the trash of a Drive or a OneDrive every hour.
const SKIP_TRASH: [(&str, &str); 2] = [
    ("RCLONE_DRIVE_USE_TRASH", "false"),
    ("RCLONE_ONEDRIVE_HARD_DELETE", "true"),
];

/// Passes what a command prints to `rclone`, and writes down how the command ended.
const RECEIVE: &str = r#"
rclone=$1 target=$2 notes=$3; shift 3
{ "$@" 2>"$notes/errors"; echo $? >"$notes/status"; } | "$rclone" rcat "$target"
"#;

/// Passes a file to a command, and writes down how `rclone` ended.
const SEND: &str = r#"
rclone=$1 target=$2 notes=$3; shift 3
{ "$rclone" cat "$target" 2>"$notes/errors"; echo $? >"$notes/status"; } | "$@"
"#;

/// How many bytes are read at a time.
const PIECE: u64 = 64 * 1024 * 1024;

const CHECK_FILE: &str = ".layer8-check";

/// What `rclone crypt` adds to the name of a file that it encrypts and whose name it keeps readable.
pub const ENCRYPTED_SUFFIX: &str = ".bin";

/// The place in the settings that encrypts what is kept, unless one of the user's own places is called so.
const ENCRYPTING: &str = "layer8-encrypted";

/// Settings that make `rclone` run a program on this computer.
const UNSAFE_SETTINGS: [&str; 2] = ["ssh", "bearer_token_command"];

/// Settings by their name, for each of the places that they're about.
pub type Sections = BTreeMap<String, BTreeMap<String, String>>;

/// A place that is reached with `rclone`, for as long as this isn't dropped.
pub struct Storage {
    program: String,
    config: NamedTempFile,
    root: String,
    /// The place in the settings that encrypts what is kept, when it is kept encrypted.
    encrypting: Option<String>,
    /// Whether the settings already say how an SFTP server identifies itself.
    knows_host: bool,
    uses_ftp: bool,
}

/// Whether a place is checked for the first time, which is the only time that an SFTP server is believed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visit {
    First,
    Again,
}

/// How much space a place has, as far as it tells. What it doesn't tell is unknown, which isn't none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub used: Option<u64>,
    pub free: Option<u64>,
    pub total: Option<u64>,
}

/// What a command handed over to be kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Received {
    pub size: u64,
    /// What the command said besides what it handed over.
    pub said: String,
}

/// What `rclone about` tells. A Drive over its limit has less than nothing free.
#[derive(Deserialize)]
struct About {
    used: Option<i64>,
    free: Option<i64>,
    total: Option<i64>,
}

impl From<About> for Usage {
    fn from(about: About) -> Self {
        let bytes = |number: Option<i64>| number.map(|number| u64::try_from(number).unwrap_or(0));

        Self {
            used: bytes(about.used),
            free: bytes(about.free),
            total: bytes(about.total),
        }
    }
}

#[derive(Deserialize)]
struct Stat {
    #[serde(rename = "Size")]
    size: u64,
    #[serde(rename = "Hashes", default)]
    hashes: BTreeMap<String, String>,
}

/// A file in a folder.
#[derive(Deserialize)]
pub struct Entry {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Size")]
    pub size: u64,
}

impl Storage {
    pub fn open(config: &str, folder: &str) -> laravel::Result<Self> {
        let name = remote_name(config).unwrap_or_default();
        let places = sections(config);

        Ok(Self {
            program: program(),
            config: private_file(config)?,
            root: format!("{name}:{folder}"),
            encrypting: None,
            knows_host: places.values().any(|settings| settings.contains_key("host_keys")),
            uses_ftp: places
                .values()
                .any(|settings| settings.get("type").is_some_and(|kind| kind == "ftp")),
        })
    }

    /// A place whose files are encrypted with `rclone crypt` and this key, with their names kept readable, so
    /// that lists and retention work with them, and `rclone` with the key opens them without Layer8.
    pub async fn open_encrypted(config: &str, folder: &str, key: &CryptKey) -> Result<Self, String> {
        let plain = Self::open(config, folder).map_err(|error| error.to_string())?;
        let names = sections(config);
        let name = (1..)
            .map(|number| match number {
                1 => ENCRYPTING.to_owned(),
                number => format!("{ENCRYPTING}-{number}"),
            })
            .find(|name| !names.contains_key(name))
            .unwrap_or_default();
        let encrypting = crypt_section(&name, &plain.root, key).await?;

        Ok(Self {
            config: private_file(&format!("{}\n\n{encrypting}", config.trim_end()))
                .map_err(|error| error.to_string())?,
            encrypting: Some(name),
            ..plain
        })
    }

    pub fn is_encrypted(&self) -> bool {
        self.encrypting.is_some()
    }

    /// Checks that backups can be kept there, and asks how much space is left. The space is `None` when the
    /// place didn't answer that this time.
    pub async fn inspect(&self, visit: Visit) -> Result<Option<Usage>, String> {
        let deadline = Instant::now() + CHECK_LIMIT;
        self.check(visit, deadline).await?;

        Ok(self.usage(deadline).await)
    }

    /// Writes, reads, and deletes something, which is everything that backups need.
    async fn check(&self, visit: Visit, deadline: Instant) -> Result<(), String> {
        let target = self.path(CHECK_FILE);
        let mut write = self.step(["rcat", &target], deadline).input(CHECK_FILE);

        if visit == Visit::First && !self.knows_host {
            write = write.env(REMEMBER_HOST.0, REMEMBER_HOST.1);
        }

        run(write).await?;
        let read = run(self.step(["cat", &target], deadline)).await?;
        run(self.step(["deletefile", &target], deadline).envs(SKIP_TRASH)).await?;

        if read.output() == CHECK_FILE {
            Ok(())
        } else {
            Err(lang::get!("What was kept there came back differently."))
        }
    }

    /// Keeps what a command prints, and returns its size with what the command said besides. Nothing is kept
    /// under this path unless the command succeeds. `explain` puts in words why the command didn't, from its exit
    /// code and what it said.
    pub async fn receive(
        &self,
        command: Vec<String>,
        path: &str,
        explain: impl FnOnce(Option<i32>, &str) -> String,
    ) -> Result<Received, String> {
        let target = self.path(path);
        let partial = format!("{target}.partial");
        let said = self.take_in(command, &partial, explain).await?;
        self.name(&partial, &target).await?;

        Ok(Received {
            size: self.size(&target).await?,
            said,
        })
    }

    /// Copies a file of another place here under the same name. `check` gets the size and the checksums of what
    /// arrived, and the copy gets the name only when `check` accepts it, and never over what is there.
    pub async fn copy_from(
        &self,
        source: &Storage,
        path: &str,
        check: impl FnOnce(u64, &BTreeMap<String, String>) -> Result<(), String>,
    ) -> Result<(), String> {
        let target = self.path(path);
        let partial = format!("{target}.partial");
        self.take_in(source.reader(path), &partial, |_, said| explain(said))
            .await?;

        let checked = match self.stat_at(&partial).await {
            Ok((size, checksums)) => check(size, &checksums),
            Err(failure) => Err(failure),
        };
        if let Err(failure) = checked {
            let _ = run(self.rclone(["deletefile", &partial])).await;
            return Err(failure);
        }

        self.name(&partial, &target).await
    }

    /// Whether a file here holds what the file of the same name at another place does, by reading both whole,
    /// which also tells whether the key here opens it.
    pub async fn holds_same(&self, source: &Storage, path: &str) -> Result<bool, String> {
        let theirs = source.checksum(path).await?;
        match self.checksum(path).await {
            Ok(ours) => Ok(ours == theirs),
            Err(failure) if is_undecryptable(&failure) => Ok(false),
            Err(failure) => Err(failure),
        }
    }

    /// Keeps what a command prints as `partial`, and returns what the command said besides. Nothing is left of it
    /// when the command fails.
    async fn take_in(
        &self,
        command: Vec<String>,
        partial: &str,
        explain: impl FnOnce(Option<i32>, &str) -> String,
    ) -> Result<String, String> {
        let notes = TempDir::new().map_err(|error| error.to_string())?;
        let said = match run(self.pipeline(RECEIVE, partial, &notes, command)).await {
            Ok(_) => match note(&notes, "status").trim().parse() {
                Ok(0) => Ok(note(&notes, "errors")),
                status => Err(explain(status.ok(), &note(&notes, "errors"))),
            },
            Err(failure) => Err(failure),
        };

        if said.is_err() {
            let _ = run(self.rclone(["deletefile", partial])).await;
        }

        said
    }

    /// Gives what arrived as `partial` its name, unless something has that name already, which stays as it is.
    async fn name(&self, partial: &str, target: &str) -> Result<(), String> {
        let is_free = match self.file_size(target).await {
            Ok(None) => Ok(()),
            Ok(Some(_)) => Err(lang::get!(
                "A file of the same name is already there, so nothing was replaced. Try again in a moment."
            )),
            Err(failure) => Err(failure),
        };
        if let Err(failure) = is_free {
            let _ = run(self.rclone(["deletefile", partial])).await;
            return Err(failure);
        }

        run(self.rclone(["moveto", partial, target])).await?;

        Ok(())
    }

    /// Feeds a file to a command, and returns what the command prints. `explain` puts in words why the command
    /// failed, from its exit code and what it said.
    pub async fn send(
        &self,
        path: &str,
        command: Vec<String>,
        explain: impl FnOnce(Option<i32>, &str) -> String,
    ) -> Result<String, String> {
        let notes = TempDir::new().map_err(|error| error.to_string())?;
        let result = ended(self.pipeline(SEND, &self.path(path), &notes, command)).await;
        let refused = |result: &ProcessResult| explain(result.exit_code(), &result.error_output());

        match (result, ending(&notes)) {
            // The command stopped listening, and knows best why...
            (Ok(result), Err(_)) if !result.successful() && was_interrupted(&notes) => Err(refused(&result)),
            (_, Err(failure)) | (Err(failure), _) => Err(failure),
            (Ok(result), Ok(())) if !result.successful() => Err(refused(&result)),
            (Ok(result), Ok(())) => Ok(result.output().into_owned()),
        }
    }

    /// Copies a file here, and returns its size. Nothing is kept under this path unless all of it arrived.
    pub async fn upload(&self, file: &Path, path: &str) -> Result<u64, String> {
        let target = self.path(path);
        let partial = format!("{target}.partial");
        let source = file.display().to_string();

        if let Err(failure) = run(self.rclone(["copyto", &source, &partial]).forever()).await {
            // There may be nothing to delete, and the reason above matters more...
            let _ = run(self.rclone(["deletefile", &partial])).await;
            return Err(failure);
        }

        run(self.rclone(["moveto", &partial, &target])).await?;
        self.size(&target).await
    }

    pub async fn download(&self, path: &str, file: &Path) -> Result<(), String> {
        let target = file.display().to_string();

        run(self.rclone(["copyto", &self.path(path), &target]).forever()).await?;

        Ok(())
    }

    /// The files directly in a folder as they lie there, which is empty when it doesn't exist. An encrypted file
    /// ends in [`ENCRYPTED_SUFFIX`].
    pub async fn list(&self, folder: &str) -> Result<Vec<Entry>, String> {
        match run(self.rclone(["lsjson", "--files-only", &self.plain_path(folder)])).await {
            Ok(listed) => serde_json::from_slice(listed.output_bytes()).map_err(|error| error.to_string()),
            Err(failure) if is_missing(&failure) => Ok(Vec::new()),
            Err(failure) => Err(failure),
        }
    }

    /// Deletes a file as it lies there, such as one that [`stored`] names.
    pub async fn delete(&self, path: &str) -> Result<(), String> {
        match run(self.rclone(["deletefile", &self.plain_path(path)])).await {
            Err(failure) if !is_missing(&failure) => Err(failure),
            _ => Ok(()),
        }
    }

    /// Deletes what interrupted backups left behind in a folder, encrypted or not.
    pub async fn tidy(&self, folder: &str) -> Result<(), String> {
        let folder = self.plain_path(folder);
        let partial = format!("*.partial{{,{ENCRYPTED_SUFFIX}}}");

        run(self.rclone(["delete", &folder, "--include", &partial, "--min-age", "1d"])).await?;

        Ok(())
    }

    /// Keeps a short text as it is, also at a place that encrypts what it keeps.
    pub async fn write_plain(&self, path: &str, text: &str) -> Result<(), String> {
        run(self.rclone(["rcat", &self.plain_path(path)]).input(text.to_owned())).await?;

        Ok(())
    }

    pub async fn read_plain(&self, path: &str) -> Result<String, String> {
        Ok(run(self.rclone(["cat", &self.plain_path(path)]))
            .await?
            .output()
            .into_owned())
    }

    pub async fn has_plain_file(&self, path: &str) -> Result<bool, String> {
        Ok(self.file_size(&self.plain_path(path)).await?.is_some())
    }

    pub async fn matches_size_and_key(&self, path: &str, size: u64) -> Result<bool, String> {
        let target = self.path(path);
        if self.file_size(&target).await? != Some(size) {
            return Ok(false);
        }
        if !self.is_encrypted() {
            return Ok(true);
        }

        match run(self.rclone(["cat", "--offset", "0", "--count", "1", &target])).await {
            Ok(_) => Ok(true),
            Err(failure) if is_undecryptable(&failure) => Ok(false),
            Err(failure) => Err(failure),
        }
    }

    /// The size of a file, and its checksums of every kind that the place knows, which is none where it's
    /// encrypted.
    pub async fn stat(&self, path: &str) -> Result<(u64, BTreeMap<String, String>), String> {
        self.stat_at(&self.path(path)).await
    }

    /// A command that prints a file of this place, for a pipeline that keeps it at another one.
    pub fn reader(&self, path: &str) -> Vec<String> {
        let config = format!("RCLONE_CONFIG={}", self.config.path().display());

        [
            "env".to_owned(),
            config,
            self.program.clone(),
            "cat".to_owned(),
            self.path(path),
        ]
        .into()
    }

    /// Reads a piece of a file, because a whole one can be larger than the memory.
    pub async fn read(&self, path: &str, offset: u64) -> Result<Vec<u8>, String> {
        let (offset, count) = (offset.to_string(), PIECE.to_string());
        let read = self.rclone(["cat", "--offset", &offset, "--count", &count, &self.path(path)]);

        Ok(run(read).await?.output_bytes().to_vec())
    }

    /// The settings as `rclone` left them, because it renews logins and remembers servers there. What encrypts
    /// isn't part of them.
    pub fn config(&self) -> laravel::Result<String> {
        let config = fs::read_to_string(self.config.path())?;

        Ok(match &self.encrypting {
            Some(name) => without_section(&config, name),
            None => config,
        })
    }

    async fn stat_at(&self, target: &str) -> Result<(u64, BTreeMap<String, String>), String> {
        let stat = run(self.rclone(["lsjson", "--stat", "--hash", "--files-only", target])).await?;

        serde_json::from_slice::<Option<Stat>>(stat.output_bytes())
            .map_err(|error| error.to_string())?
            .map(|Stat { size, hashes }| (size, hashes))
            .ok_or_else(|| lang::get!("The backup isn't there anymore."))
    }

    /// The MD5 of what a file holds, read whole where it's kept.
    async fn checksum(&self, path: &str) -> Result<String, String> {
        let summed = run(self
            .rclone(["hashsum", "md5", "--download", &self.path(path)])
            .forever())
        .await?;

        summed
            .output()
            .split_whitespace()
            .next()
            .map(str::to_lowercase)
            .ok_or_else(|| lang::get!("The backup isn't there anymore."))
    }

    async fn size(&self, target: &str) -> Result<u64, String> {
        self.file_size(target)
            .await?
            .ok_or_else(|| lang::get!("The backup isn't there anymore."))
    }

    async fn file_size(&self, target: &str) -> Result<Option<u64>, String> {
        // With --files-only a missing file is JSON null even on S3, where --stat alone reports a directory.
        let stat = run(self.rclone(["lsjson", "--stat", "--files-only", target])).await?;

        serde_json::from_slice::<Option<Stat>>(stat.output_bytes())
            .map(|entry| entry.map(|file| file.size))
            .map_err(|error| error.to_string())
    }

    async fn usage(&self, deadline: Instant) -> Option<Usage> {
        let about = run(self.step(["about", "--json", &self.root], deadline)).await.ok()?;

        serde_json::from_slice::<About>(about.output_bytes())
            .ok()
            .map(Usage::from)
    }

    /// A step of a check, which only has what is left of the check's time.
    fn step<const N: usize>(&self, arguments: [&str; N], deadline: Instant) -> Process {
        let left = deadline
            .saturating_duration_since(Instant::now())
            .max(Duration::from_secs(1));

        self.rclone(arguments).envs(CHECK_OPTIONS).timeout(left)
    }

    fn path(&self, path: &str) -> String {
        match &self.encrypting {
            Some(name) => format!("{name}:{path}"),
            None => self.plain_path(path),
        }
    }

    fn plain_path(&self, path: &str) -> String {
        joined(&self.root, path)
    }

    fn rclone<const N: usize>(&self, arguments: [&str; N]) -> Process {
        self.prepare(Process::new([self.program.as_str()].into_iter().chain(arguments)))
            .timeout(10.minutes())
    }

    fn pipeline(&self, script: &str, target: &str, notes: &TempDir, command: Vec<String>) -> Process {
        let notes = notes.path().display().to_string();
        let arguments = ["sh", "-c", script, "sh", &self.program, target, &notes].map(str::to_owned);

        self.prepare(Process::new(arguments.into_iter().chain(command)))
            .forever()
    }

    fn prepare(&self, process: Process) -> Process {
        process
            .envs(OPTIONS)
            .env("RCLONE_CONFIG", self.config.path().display().to_string())
    }
}

/// The `rclone` that Layer8 runs: the one that `RCLONE_PATH` names, the one on the `PATH`, or else the copy
/// that Layer8 installed itself.
pub fn program() -> String {
    if let Some(path) = configured_path() {
        return path;
    }

    let installed = installed_path();

    if is_on_path() || !installed.is_file() {
        "rclone".to_owned()
    } else {
        installed.display().to_string()
    }
}

/// The `rclone` that `RCLONE_PATH` names, which comes before any other.
pub fn configured_path() -> Option<String> {
    laravel::config()
        .section::<Rclone>()
        .path
        .clone()
        .filter(|path| !path.is_empty())
}

/// Where Layer8 keeps the copy of `rclone` that it installs itself.
pub fn installed_path() -> PathBuf {
    laravel::config()
        .app
        .storage_path(format!("app/rclone/rclone{}", consts::EXE_SUFFIX))
}

/// What the `rclone` that Layer8 runs says that it is, or `None` when there's none.
pub async fn version() -> Option<String> {
    version_of(&program()).await
}

/// What a copy of `rclone` says that it is, such as "rclone v1.76.1", or `None` when it doesn't answer.
pub async fn version_of(program: &str) -> Option<String> {
    let answer = Process::new([program, "version"])
        .timeout(30.seconds())
        .run()
        .await
        .ok()?;
    let output = answer.output();
    let first = output.lines().next()?.trim();

    (answer.successful() && first.starts_with("rclone ")).then(|| first.to_owned())
}

/// The name that a file lies under at a place, which [`ENCRYPTED_SUFFIX`] ends when it's encrypted.
pub fn stored(path: &str, is_encrypted: bool) -> String {
    match is_encrypted {
        true => format!("{path}{ENCRYPTED_SUFFIX}"),
        false => path.to_owned(),
    }
}

/// A path below where a place is looked through, as `rclone` reads it.
fn joined(root: &str, path: &str) -> String {
    match root.ends_with([':', '/']) {
        true => format!("{root}{path}"),
        false => format!("{root}/{path}"),
    }
}

/// Writes settings in the format of `rclone`.
pub fn section(name: &str, settings: &[(&str, &str)]) -> String {
    let mut section = format!("[{name}]\n");

    for (key, value) in settings.iter().filter(|(_, value)| !value.is_empty()) {
        // Writing to a string can't fail...
        let _ = writeln!(section, "{key} = {value}");
    }

    section
}

/// The settings of a place on top of `remote` whose files are encrypted with this key as Layer8 keeps backups,
/// which also opens them with `rclone` alone.
pub async fn crypt_section(name: &str, remote: &str, key: &CryptKey) -> Result<String, String> {
    Ok(section(
        name,
        &[
            ("type", "crypt"),
            ("remote", remote),
            ("password", &obscure(&key.password).await?),
            ("password2", &obscure(&key.salt).await?),
            ("filename_encryption", "off"),
            ("directory_name_encryption", "false"),
            ("suffix", ENCRYPTED_SUFFIX),
        ],
    ))
}

/// Hides a password the way that `rclone` expects it in its settings.
pub async fn obscure(password: &str) -> Result<String, String> {
    let process = Process::new([program().as_str(), "obscure", "-"]).input(password.to_owned());

    Ok(run(process).await?.output().trim().to_owned())
}

/// Finds the place that settings are about, which is the one that no other place builds upon.
pub fn remote_name(config: &str) -> Option<String> {
    let sections = sections(config);
    let is_used = |name: &str| {
        let prefix = format!("{name}:");
        sections
            .values()
            .any(|settings| settings.values().any(|value| value.starts_with(&prefix)))
    };
    let mut names = sections.keys().filter(|name| !is_used(name));

    names.next().filter(|_| names.next().is_none()).cloned()
}

/// Writes settings that someone pasted the way that `rclone` understood them, because it accepts more
/// notations than [`sections`] does.
pub async fn normalize(config: &str) -> Result<String, String> {
    let file = private_file(config).map_err(|error| error.to_string())?;
    let dump = Process::new([program().as_str(), "config", "dump"])
        .envs(OPTIONS)
        .env("RCLONE_CONFIG", file.path().display().to_string());
    let unreadable = || lang::get!("These settings couldn't be read.");
    let dump = run(dump).await.map_err(|failure| {
        if failure.contains("config file") {
            unreadable()
        } else {
            failure
        }
    })?;
    let found: Sections = serde_json::from_slice(dump.output_bytes()).map_err(|error| error.to_string())?;

    let is_simple = |text: &str| {
        text.chars()
            .all(|character| character.is_alphanumeric() || " _-.+@".contains(character))
    };
    let is_readable = found.iter().all(|(name, settings)| {
        is_simple(name)
            && settings
                .iter()
                .all(|(key, value)| is_simple(key) && !value.contains(['\n', '\r']))
    });

    if !is_readable {
        return Err(unreadable());
    }

    let sections: Vec<String> = found
        .iter()
        .map(|(name, settings)| {
            let settings: Vec<_> = settings
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();

            section(name, &settings)
        })
        .collect();

    Ok(sections.join("\n"))
}

/// Whether settings would let someone run programs on this computer.
pub fn is_unsafe(config: &str) -> bool {
    let is_unsafe = |name: &str| {
        let name = name.trim().to_lowercase();

        UNSAFE_SETTINGS.contains(&name.as_str()) || name.starts_with("global.") || name.starts_with("override.")
    };

    sections(config).values().flatten().any(|(key, value)| {
        // A value can describe another place with settings of its own, such as `:sftp,ssh=...:`...
        let mut inner = value
            .split([',', ' ', '"', '\''])
            .filter_map(|part| Some(part.split_once('=')?.0));

        is_unsafe(key) || inner.any(is_unsafe)
    })
}

/// Whether settings reach the files of the computer that Layer8 runs on, by themselves or through another
/// place, such as an alias of a folder there.
pub fn reaches_this_computer(config: &str) -> bool {
    let is_local = |reference: &str| match reference.split_once(':') {
        None => true,
        // A place described in the value itself, such as `:local:` or `:s3,provider=AWS:`...
        Some(("", _)) => reference.starts_with(":local"),
        // A drive letter on Windows...
        Some((name, _)) => name.len() == 1,
    };

    sections(config).values().any(|settings| {
        settings.get("type").is_some_and(|kind| kind == "local")
            || ["remote", "upstreams"]
                .iter()
                .filter_map(|key| settings.get(*key))
                .flat_map(|value| value.split_whitespace())
                .map(|reference| reference.split_once('=').map_or(reference, |(_, place)| place))
                .any(is_local)
    })
}

/// Whether settings lead to a place that they don't name with a section of their own: one described in the value
/// itself, such as `:sftp,host=nas:folder`, or a name of one letter, which `rclone` reads as a drive on Windows.
/// Where such a place is can't be told, so neither can the backups behind it.
pub fn leads_to_an_unnamed_place(config: &str) -> bool {
    let is_unnamed = |reference: &str| {
        let place = match reference.starts_with(':') {
            true => reference,
            false => reference.split_once('=').map_or(reference, |(_, place)| place),
        };

        place.starts_with(':') || place.split_once(':').is_some_and(|(name, _)| name.chars().count() == 1)
    };

    sections(config).values().any(|settings| {
        ["remote", "upstreams"]
            .iter()
            .filter_map(|key| settings.get(*key))
            .flat_map(|value| value.split_whitespace())
            .any(is_unnamed)
    })
}

/// Replaces settings of the only place in them, or adds them.
pub fn with_settings(config: &str, settings: &[(&str, &str)]) -> String {
    let keys: Vec<&str> = settings.iter().map(|(key, _)| *key).collect();
    let added: Vec<String> = settings.iter().map(|(key, value)| format!("{key} = {value}")).collect();

    format!("{}\n{}\n", without_settings(config, &keys).trim_end(), added.join("\n"))
}

/// The settings of the only place in them without these.
pub fn without_settings(config: &str, keys: &[&str]) -> String {
    let is_removed = |line: &&str| keys.iter().any(|key| line.starts_with(&format!("{key} = ")));
    let kept: Vec<&str> = config.lines().filter(|line| !is_removed(line)).collect();

    format!("{}\n", kept.join("\n"))
}

/// The settings without the place of this name, wherever `rclone` put it when it wrote them again.
fn without_section(config: &str, name: &str) -> String {
    let header = format!("[{name}]");
    let mut is_removed = false;
    let kept: Vec<&str> = config
        .lines()
        .filter(|line| {
            let line = line.trim();

            if line.starts_with('[') {
                is_removed = line == header;
            }

            !is_removed
        })
        .collect();

    format!("{}\n", kept.join("\n").trim_end())
}

/// How the server of these settings identified itself when it was first connected.
pub fn known_host(config: &str) -> Option<String> {
    sections(config)
        .into_values()
        .find_map(|mut settings| settings.remove("host_keys"))
}

pub fn sections(config: &str) -> Sections {
    let mut sections = Sections::new();
    let mut current = None;

    for line in config.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            current = Some(sections.entry(name.to_owned()).or_default());
        } else if !line.starts_with(['#', ';'])
            && let Some((key, value)) = line.split_once('=')
            && let Some(settings) = &mut current
        {
            settings.insert(key.trim().to_lowercase(), value.trim().to_owned());
        }
    }

    sections
}

async fn run(process: Process) -> Result<ProcessResult, String> {
    let result = ended(process).await?;

    match result.successful() {
        true => Ok(result),
        false => Err(explain(&result.error_output())),
    }
}

/// How a program ended, whatever its exit code, unless it didn't start or took too long.
async fn ended(process: Process) -> Result<ProcessResult, String> {
    match process.run().await {
        Ok(result) => Ok(result),
        Err(error) if is_not_installed(&error) => Err(lang::get!(
            "rclone isn't installed on the computer Layer8 runs on. rclone:install installs it."
        )),
        Err(error) if error.is::<ProcessTimedOut>() => Err(lang::get!("It took too long.")),
        Err(error) => Err(error.to_string()),
    }
}

/// How the first command of a pipeline ended, when that is `rclone`.
fn ending(notes: &TempDir) -> Result<(), String> {
    if note(notes, "status").trim() == "0" {
        Ok(())
    } else {
        Err(explain(&note(notes, "errors")))
    }
}

/// What a pipeline wrote down about its first command.
fn note(notes: &TempDir, name: &str) -> String {
    fs::read_to_string(notes.path().join(name)).unwrap_or_default()
}

/// Whether the first command of a pipeline only ended because the second one did: it said nothing, or it
/// couldn't write to the second anymore, which each system words its own way.
fn was_interrupted(notes: &TempDir) -> bool {
    let errors = note(notes, "errors");

    errors.trim().is_empty() || errors.contains("write /dev/stdout") || errors.contains("broken pipe")
}

fn is_on_path() -> bool {
    let name = format!("rclone{}", consts::EXE_SUFFIX);

    env::var_os("PATH").is_some_and(|paths| env::split_paths(&paths).any(|folder| folder.join(&name).is_file()))
}

fn is_not_installed(error: &laravel::Error) -> bool {
    error
        .downcast_ref::<io::Error>()
        .is_some_and(|error| error.kind() == io::ErrorKind::NotFound)
}

pub fn is_missing(failure: &str) -> bool {
    ["object not found", "directory not found", "file not found"]
        .iter()
        .any(|reason| failure.contains(reason))
}

/// Whether a place said that it has no room left.
pub fn says_full(failure: &str) -> bool {
    ["storageQuotaExceeded", "No space left", "QuotaExceeded"]
        .iter()
        .any(|reason| failure.contains(reason))
}

fn is_undecryptable(failure: &str) -> bool {
    [
        "failed to authenticate decrypted block",
        "file is too short to be encrypted",
        "file has truncated block header",
        "not an encrypted file",
    ]
    .iter()
    .any(|reason| failure.contains(reason))
        || failure.contains(&lang::get!(
            "Its key doesn't open this backup, or the file is cut short."
        ))
}

/// Puts what a program complained about in words, followed by its own.
pub fn explain(errors: &str) -> String {
    let line = errors.lines().rfind(|line| !line.trim().is_empty()).unwrap_or_default();
    let line = ["ERROR : ", "CRITICAL: ", "NOTICE: "]
        .iter()
        .find_map(|level| Some(line.split_once(level)?.1))
        .unwrap_or(line);
    // What comes before these is about how `rclone` works...
    let detail = ["api error ", "NewFs: "]
        .iter()
        .find_map(|prefix| Some(line.split_once(prefix)?.1))
        .unwrap_or(line);
    let detail: String = detail.trim().chars().take(300).collect();
    let mentions = |reasons: &[&str]| reasons.iter().any(|reason| line.contains(reason));

    // What `rclone` advises about a key that changed is for its own command line, and Layer8 has a step for it...
    if mentions(&[
        "host key mismatch",
        "Host key verification failed",
        "no common algorithm for host key",
    ]) {
        return lang::get!("The server identified itself differently than before.");
    }

    let explanation = if mentions(&[
        "unable to authenticate",
        "Permission denied",
        "530 ",
        "SignatureDoesNotMatch",
        "InvalidAccessKeyId",
        "AccessDenied",
        "StatusCode: 401",
        "StatusCode: 403",
        "invalid_grant",
        "invalid_client",
    ]) {
        lang::get!("The login was refused.")
    } else if mentions(&[
        "no such host",
        "connection refused",
        "actively refused",
        "i/o timeout",
        "Connection timed out",
        "unreachable",
    ]) {
        lang::get!("It couldn't be reached.")
    } else if mentions(&["NoSuchBucket"]) {
        lang::get!("This bucket doesn't exist.")
    } else if says_full(line) {
        lang::get!("There's no space left.")
    } else if is_undecryptable(line) {
        return lang::get!("Its key doesn't open this backup, or the file is cut short.");
    } else if detail.is_empty() {
        return lang::get!("It stopped without saying why.");
    } else {
        return detail;
    };

    format!("{explanation} ({detail})")
}
