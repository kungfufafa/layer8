//! Keeps files at other places with the `rclone` program, which knows dozens of them.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;
use std::{fs, io};

use laravel::lang;
use laravel::prelude::*;
use laravel::process::{Process, ProcessResult, ProcessTimedOut};
use serde::Deserialize;
use tempfile::{NamedTempFile, TempDir};

use crate::support::ssh::private_file;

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

/// Remembers how a server identified itself. Only for the first time, because `rclone` would also
/// accept another kind of key later.
const REMEMBER_HOST: (&str, &str) = ("RCLONE_SFTP_PIN_HOST_KEY", "true");

/// Passes what a command prints to `rclone`, and writes down how the command ended.
const RECEIVE: &str = r#"
target=$1 notes=$2; shift 2
{ "$@" 2>"$notes/errors"; echo $? >"$notes/status"; } | rclone rcat "$target"
"#;

/// Passes a file to a command, and writes down how `rclone` ended.
const SEND: &str = r#"
target=$1 notes=$2; shift 2
{ rclone cat "$target" 2>"$notes/errors"; echo $? >"$notes/status"; } | "$@"
"#;

/// How many bytes are read at a time.
const PIECE: u64 = 64 * 1024 * 1024;

const CHECK_FILE: &str = ".layer8-check";

/// Settings that make `rclone` run a program on this computer.
const UNSAFE_SETTINGS: [&str; 2] = ["ssh", "bearer_token_command"];

/// Settings by their name, for each of the places that they're about.
pub type Sections = BTreeMap<String, BTreeMap<String, String>>;

/// A place that is reached with `rclone`, for as long as this isn't dropped.
pub struct Storage {
    config: NamedTempFile,
    root: String,
}

#[derive(Deserialize)]
struct Stat {
    #[serde(rename = "Size")]
    size: u64,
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

        Ok(Self {
            config: private_file(config)?,
            root: format!("{name}:{folder}"),
        })
    }

    /// Writes, reads, and deletes something, which is everything that backups need.
    pub async fn check(&self) -> Result<(), String> {
        let target = self.path(CHECK_FILE);
        let write = self.rclone(["rcat", &target]).env(REMEMBER_HOST.0, REMEMBER_HOST.1);

        run(write.input(CHECK_FILE)).await?;
        let read = run(self.rclone(["cat", &target])).await?;
        run(self.rclone(["deletefile", &target])).await?;

        if read.output() == CHECK_FILE {
            Ok(())
        } else {
            Err(lang::get!("What was kept there came back differently."))
        }
    }

    /// Keeps what a command prints, and returns its size. Nothing is kept under this path unless the
    /// command succeeds.
    pub async fn receive(&self, command: Vec<String>, path: &str) -> Result<u64, String> {
        let notes = TempDir::new().map_err(|error| error.to_string())?;
        let target = self.path(path);
        let partial = format!("{target}.partial");

        let received = match run(self.pipeline(RECEIVE, &partial, &notes, command)).await {
            Ok(_) => ending(&notes),
            Err(failure) => Err(failure),
        };

        if let Err(failure) = received {
            // There may be nothing to delete, and the reason above matters more...
            let _ = run(self.rclone(["deletefile", &partial])).await;
            return Err(failure);
        }

        run(self.rclone(["moveto", &partial, &target])).await?;
        self.size(&target).await
    }

    /// Feeds a file to a command, and returns what the command prints.
    pub async fn send(&self, path: &str, command: Vec<String>) -> Result<String, String> {
        let notes = TempDir::new().map_err(|error| error.to_string())?;
        let result = run(self.pipeline(SEND, &self.path(path), &notes, command)).await;

        match (result, ending(&notes)) {
            // The command stopped listening, and knows best why...
            (Err(failure), Err(_)) if was_interrupted(&notes) => Err(failure),
            (_, Err(failure)) => Err(failure),
            (result, Ok(())) => Ok(result?.output().into_owned()),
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

    /// The files directly in a folder, which is empty when it doesn't exist.
    pub async fn list(&self, folder: &str) -> Result<Vec<Entry>, String> {
        match run(self.rclone(["lsjson", "--files-only", &self.path(folder)])).await {
            Ok(listed) => serde_json::from_slice(listed.output_bytes()).map_err(|error| error.to_string()),
            Err(failure) if is_missing(&failure) => Ok(Vec::new()),
            Err(failure) => Err(failure),
        }
    }

    pub async fn delete(&self, path: &str) -> Result<(), String> {
        match run(self.rclone(["deletefile", &self.path(path)])).await {
            Err(failure) if !is_missing(&failure) => Err(failure),
            _ => Ok(()),
        }
    }

    /// Deletes what interrupted backups left behind in a folder.
    pub async fn tidy(&self, folder: &str) -> Result<(), String> {
        let folder = self.path(folder);

        run(self.rclone(["delete", &folder, "--include", "*.partial", "--min-age", "1d"])).await?;

        Ok(())
    }

    /// Reads a piece of a file, because a whole one can be larger than the memory.
    pub async fn read(&self, path: &str, offset: u64) -> Result<Vec<u8>, String> {
        let (offset, count) = (offset.to_string(), PIECE.to_string());
        let read = self.rclone(["cat", "--offset", &offset, "--count", &count, &self.path(path)]);

        Ok(run(read).await?.output_bytes().to_vec())
    }

    /// The settings as `rclone` left them, because it renews logins and remembers servers there.
    pub fn config(&self) -> laravel::Result<String> {
        Ok(fs::read_to_string(self.config.path())?)
    }

    async fn size(&self, target: &str) -> Result<u64, String> {
        let stat = run(self.rclone(["lsjson", "--stat", target])).await?;

        serde_json::from_slice(stat.output_bytes())
            .map(|Stat { size }| size)
            .map_err(|error| error.to_string())
    }

    fn path(&self, path: &str) -> String {
        if self.root.ends_with([':', '/']) {
            format!("{}{path}", self.root)
        } else {
            format!("{}/{path}", self.root)
        }
    }

    fn rclone<const N: usize>(&self, arguments: [&str; N]) -> Process {
        self.prepare(Process::new(["rclone"].into_iter().chain(arguments)))
            .timeout(10.minutes())
    }

    fn pipeline(&self, script: &str, target: &str, notes: &TempDir, command: Vec<String>) -> Process {
        let notes = notes.path().display().to_string();
        let arguments = ["sh", "-c", script, "sh", target, &notes].map(str::to_owned);

        self.prepare(Process::new(arguments.into_iter().chain(command)))
            .forever()
    }

    fn prepare(&self, process: Process) -> Process {
        process
            .envs(OPTIONS)
            .env("RCLONE_CONFIG", self.config.path().display().to_string())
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

/// Hides a password the way that `rclone` expects it in its settings.
pub async fn obscure(password: &str) -> Result<String, String> {
    let process = Process::new(["rclone", "obscure", "-"]).input(password.to_owned());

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
    let dump = Process::new(["rclone", "config", "dump"])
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
    match process.run().await {
        Ok(result) if result.successful() => Ok(result),
        Ok(result) => Err(explain(&result.error_output())),
        Err(error) if is_not_installed(&error) => {
            Err(lang::get!("rclone isn't installed on the computer Layer8 runs on."))
        }
        Err(error) if error.is::<ProcessTimedOut>() => Err(lang::get!("It took too long.")),
        Err(error) => Err(error.to_string()),
    }
}

/// How the first command of a pipeline ended.
fn ending(notes: &TempDir) -> Result<(), String> {
    let read = |name: &str| fs::read_to_string(notes.path().join(name)).unwrap_or_default();

    if read("status").trim() == "0" {
        Ok(())
    } else {
        Err(explain(&read("errors")))
    }
}

/// Whether the first command of a pipeline only ended because the second one did.
fn was_interrupted(notes: &TempDir) -> bool {
    let errors = fs::read_to_string(notes.path().join("errors")).unwrap_or_default();

    errors.trim().is_empty() || errors.contains("broken pipe")
}

fn is_not_installed(error: &laravel::Error) -> bool {
    error
        .downcast_ref::<io::Error>()
        .is_some_and(|error| error.kind() == io::ErrorKind::NotFound)
}

fn is_missing(failure: &str) -> bool {
    ["object not found", "directory not found", "file not found"]
        .iter()
        .any(|reason| failure.contains(reason))
}

/// Puts what a program complained about in words, followed by its own.
fn explain(errors: &str) -> String {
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

    let explanation = if mentions(&["host key mismatch", "Host key verification failed"]) {
        lang::get!("The server identified itself differently than before.")
    } else if mentions(&[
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
        "i/o timeout",
        "Connection timed out",
        "unreachable",
    ]) {
        lang::get!("It couldn't be reached.")
    } else if mentions(&["NoSuchBucket"]) {
        lang::get!("This bucket doesn't exist.")
    } else if mentions(&["storageQuotaExceeded", "No space left", "QuotaExceeded"]) {
        lang::get!("There's no space left.")
    } else if detail.is_empty() {
        return lang::get!("It stopped without saying why.");
    } else {
        return detail;
    };

    format!("{explanation} ({detail})")
}
