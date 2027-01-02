//! What people do with the files of a place: look through them, fetch, keep, and delete them.

use std::process::Stdio;
use std::time::{Duration, Instant};
use std::{fmt, io};

use laravel::axum::body::Bytes;
use laravel::lang;
use laravel::process::{Process, ProcessResult, ProcessTimedOut};
use laravel::stream::{Stream, StreamExt, try_stream};
use laravel::task;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize, Serializer};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStderr, Command};
use tokio::task::JoinHandle;

use super::{OPTIONS, SKIP_TRASH, Storage, ended, explain, is_not_installed, run};

/// What looking through a place leaves out or speeds up. Links on a server and shortcuts at Google can lead
/// into a folder that the person mustn't see, and S3 would otherwise ask for the time of every file by itself.
/// What is deleted at Google and Microsoft goes to their trash, as the page promises, whatever this computer sets.
const BROWSING: [(&str, &str); 5] = [
    ("RCLONE_SFTP_SKIP_LINKS", "true"),
    ("RCLONE_DRIVE_SKIP_SHORTCUTS", "true"),
    ("RCLONE_USE_SERVER_MODTIME", "true"),
    ("RCLONE_DRIVE_USE_TRASH", "true"),
    ("RCLONE_ONEDRIVE_HARD_DELETE", "false"),
];

/// How long a folder may take to be listed, within the time that a page has.
const LIST_LIMIT: Duration = Duration::from_secs(25);

/// How long everything below a folder may take to be listed before it's deleted, within the time that deleting has.
const DEEP_LIST_LIMIT: Duration = Duration::from_secs(5 * 60);

/// How long an upload may send nothing before it counts as broken off.
const IDLE_LIMIT: Duration = Duration::from_secs(120);

/// How the name of a file starts while it's uploaded, under which nobody sees it.
const UPLOADING: &str = ".layer8-upload-";

/// How long such a file may lie before it counts as left behind by a Layer8 that stopped meanwhile.
const LEFT_BEHIND_AFTER_SECONDS: i64 = 24 * 60 * 60;

/// How many bytes of a file are read at a time while it's sent on.
const PIECE: usize = 64 * 1024;

const MAX_NAME_BYTES: usize = 255;

const MAX_NAMES: usize = 64;

/// A file or folder below where a place is looked through, by the names that lead to it. Text from a browser
/// becomes one only when no name is empty, `.` or `..`, or holds a slash or a control character, so that it
/// can't leave that folder or be read as anything but a name.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StoragePath(Vec<String>);

/// A file or folder that `rclone lsjson` told.
#[derive(Clone, Debug, Deserialize)]
pub struct FileEntry {
    /// Below the folder that was listed, such as `a/b.txt` when listing went deeper.
    #[serde(rename = "Path")]
    pub path: String,
    #[serde(rename = "Name")]
    pub name: String,
    /// Less than zero when the place doesn't tell, as for folders and Google Docs.
    #[serde(rename = "Size")]
    pub size: i64,
    #[serde(rename = "ModTime", default)]
    pub modified_at: Option<String>,
    #[serde(rename = "IsDir")]
    pub is_folder: bool,
}

/// Why something couldn't be done with the files of a place.
#[derive(Debug)]
pub enum Failure {
    /// What Layer8 refused, which whoever asked may read.
    Refused(String),
    /// What the place or `rclone` answered, which may tell where the place is and how it's reached.
    Answered(String),
}

impl From<String> for Failure {
    fn from(answer: String) -> Self {
        Self::Answered(answer)
    }
}

/// What a search below a folder found, and whether it stopped before it looked everywhere.
pub struct Found {
    pub entries: Vec<FileEntry>,
    pub is_complete: bool,
}

impl StoragePath {
    pub fn parse(text: &str) -> Option<Self> {
        if text.is_empty() {
            return Some(Self::default());
        }

        let names: Vec<String> = text.split('/').map(str::to_owned).collect();
        let is_name = |name: &String| {
            !name.is_empty()
                && name != "."
                && name != ".."
                && name.len() <= MAX_NAME_BYTES
                && !name
                    .chars()
                    .any(|character| character.is_control() || character == '\\')
        };

        (names.len() <= MAX_NAMES && names.iter().all(is_name)).then_some(Self(names))
    }

    pub fn names(&self) -> &[String] {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// The name of the file or folder itself, which the root doesn't have.
    pub fn name(&self) -> Option<&str> {
        self.0.last().map(String::as_str)
    }

    pub fn parent(&self) -> Self {
        Self(self.0[..self.0.len().saturating_sub(1)].to_vec())
    }

    /// What is in this folder under that name, unless it isn't a name.
    pub fn join(&self, name: &str) -> Option<Self> {
        let joined = Self::parse(name).filter(|path| path.0.len() == 1)?;

        Some(Self([self.0.clone(), joined.0].concat()))
    }

    /// Whether this lies inside a folder, at any depth.
    pub fn is_inside(&self, folder: &StoragePath) -> bool {
        self.0.len() > folder.0.len() && self.0.starts_with(&folder.0)
    }

    /// The folders between one that this lies inside and this, from the outermost one.
    pub fn folders_in<'a>(&'a self, folder: &StoragePath) -> impl Iterator<Item = StoragePath> + 'a {
        let from = folder.0.len() + 1;

        (from..self.0.len()).map(|depth| Self(self.0[..depth].to_vec()))
    }

    /// What lies below this folder at a path that a listing of it told.
    pub fn below(&self, path: &str) -> Option<Self> {
        let below = Self::parse(path)?;

        Some(Self([self.0.clone(), below.0].concat()))
    }
}

impl fmt::Display for StoragePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0.join("/"))
    }
}

impl Serialize for StoragePath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl FileEntry {
    /// Where it is, below the folder that was listed.
    pub fn at(&self, folder: &StoragePath) -> Option<StoragePath> {
        folder.below(&self.path)
    }

    pub fn size(&self) -> Option<u64> {
        u64::try_from(self.size).ok().filter(|_| !self.is_folder)
    }

    /// Whether it's a file that is still being uploaded, which isn't shown until it arrived whole.
    pub fn is_uploading(&self) -> bool {
        !self.is_folder && self.name.starts_with(UPLOADING) && self.name.ends_with(".partial")
    }

    /// Whether it's such a file that a Layer8 left behind when it stopped during the upload, a day ago or more.
    pub fn is_left_behind(&self) -> bool {
        let started = self
            .name
            .strip_prefix(UPLOADING)
            .and_then(|rest| rest.split('-').next()?.parse::<i64>().ok());

        self.is_uploading()
            && started
                .is_none_or(|started| laravel::now().timestamp().as_second() - started > LEFT_BEHIND_AFTER_SECONDS)
    }
}

impl Storage {
    /// What is directly in a folder, or `None` when it doesn't exist.
    pub async fn entries(&self, folder: &StoragePath) -> Result<Option<Vec<FileEntry>>, Failure> {
        let listing = self.browse(["lsjson", "--no-mimetype", "--", &self.at(folder)]);

        let result = ended(listing.timeout(LIST_LIMIT)).await?;

        Ok(told(result)?)
    }

    /// Everything below a folder at any depth, or `None` when it doesn't exist.
    pub async fn everything_in(&self, folder: &StoragePath) -> Result<Option<Vec<FileEntry>>, Failure> {
        let listing = self.browse(["lsjson", "-R", "--no-mimetype", "--", &self.at(folder)]);

        let result = ended(listing.timeout(DEEP_LIST_LIMIT)).await?;

        Ok(told(result)?)
    }

    /// The file or folder at a path, or `None` when there's nothing there.
    pub async fn entry(&self, path: &StoragePath) -> Result<Option<FileEntry>, Failure> {
        let target = self.at(path);
        let stat = || self.browse(["lsjson", "--stat", "--no-mimetype", "--", &target]);
        let started = Instant::now();
        let mut result = ended(stat().timeout(LIST_LIMIT)).await?;

        // Some FTP servers answer MLSD for a missing name with 501. Only LIST gives rclone a missing-path exit code.
        if self.uses_ftp && result.exit_code() == Some(1) {
            let left = LIST_LIMIT.saturating_sub(started.elapsed()).max(Duration::from_secs(1));
            result = ended(stat().env("RCLONE_FTP_DISABLE_MLSD", "true").timeout(left)).await?;
        }
        let Some(entry) = told::<FileEntry>(result)? else {
            return Ok(None);
        };

        // SFTP's empty folders and S3's missing prefixes can both return a nameless directory...
        if entry.is_folder && entry.name.is_empty() {
            let is_there = match path.name() {
                None => true,
                Some(_) if self.entries(path).await?.is_some_and(|inside| !inside.is_empty()) => true,
                Some(name) => self
                    .entries(&path.parent())
                    .await?
                    .is_some_and(|entries| entries.iter().any(|entry| entry.name == name && entry.is_folder)),
            };
            let name = path.name().unwrap_or_default().to_owned();

            return Ok(is_there.then(|| FileEntry {
                path: name.clone(),
                name,
                ..entry
            }));
        }

        Ok(Some(entry))
    }

    /// The files and folders below a folder, at any depth, that `matches` lets through. It stops at `limit`
    /// of them, or after `time`, and then says that it didn't look everywhere.
    pub async fn search(
        &self,
        folder: &StoragePath,
        matches: impl Fn(&FileEntry) -> bool,
        limit: usize,
        time: Duration,
    ) -> Result<Found, Failure> {
        let listing = self.browse(["lsjson", "-R", "--no-mimetype", "--", &self.at(folder)]);
        let mut process = listing
            .timeout(time)
            .start()
            .map_err(|error| match is_not_installed(&error) {
                true => not_installed(),
                false => error.to_string(),
            })?;
        let mut chunks = process.chunks();
        let (mut entries, mut line) = (Vec::new(), Vec::new());
        let mut has_answered = false;

        while let Some(chunk) = chunks.next().await {
            for &byte in chunk.bytes() {
                if byte != b'\n' {
                    line.push(byte);
                    continue;
                }

                // `rclone` writes one entry a line, with a comma after all but the last, after a line of its own
                // that it writes before it asks the place anything...
                let text = String::from_utf8_lossy(&line);
                has_answered |= text.trim() != "[";
                let found = serde_json::from_str::<FileEntry>(text.trim().trim_end_matches(','));
                line.clear();

                if let Ok(entry) = found
                    && matches(&entry)
                {
                    entries.push(entry);
                }
                if entries.len() >= limit {
                    return Ok(Found {
                        entries,
                        is_complete: false,
                    });
                }
            }
        }

        match process.wait().await {
            Ok(ended) if ended.successful() => Ok(Found {
                entries,
                is_complete: true,
            }),
            // A place that never said anything wasn't looked through at all...
            Err(error) if error.is::<ProcessTimedOut>() && !has_answered => {
                Err(Failure::Refused(lang::get!("It took too long.")))
            }
            Err(error) if error.is::<ProcessTimedOut>() => Ok(Found {
                entries,
                is_complete: false,
            }),
            Ok(ended) => Err(explain(&ended.error_output()).into()),
            Err(error) => Err(error.to_string().into()),
        }
    }

    /// The contents of a file at the pace that they're read, which ends with an error rather than early when
    /// `rclone` fails or less than `size` came. Dropping it stops `rclone`.
    pub fn fetch(
        self,
        path: &StoragePath,
        size: Option<u64>,
    ) -> Result<impl Stream<Item = laravel::Result<Bytes>> + Send + 'static, Failure> {
        let mut rclone = self
            .piped(["cat", "--", &self.at(path)])
            .stdout(Stdio::piped())
            .spawn()
            .map_err(not_started)?;
        let mut output = rclone
            .stdout
            .take()
            .ok_or_else(|| lang::get!("It stopped without saying why."))?;
        let errors = read_errors(rclone.stderr.take());

        Ok(try_stream! {
            // The settings file lives as long as `rclone` reads it...
            let _storage = self;
            let mut piece = vec![0; PIECE];
            let mut sent = 0;

            loop {
                let read = output.read(&mut piece).await?;
                if read == 0 {
                    break;
                }

                sent += read as u64;
                yield Bytes::copy_from_slice(&piece[..read]);
            }

            if !rclone.wait().await?.success() {
                Err(laravel::Error::msg(explain(&errors.await.unwrap_or_default())))?;
            }
            if size.is_some_and(|size| size != sent) {
                Err(laravel::Error::msg("the file changed while it was read"))?;
            }
        })
    }

    /// Keeps what a stream holds as a file, and returns its size. It goes under a name of its own first, so
    /// that nothing is at `path` unless all of it arrived. More than `limit` bytes, or a file that someone else
    /// put at `path` meanwhile when `replaces` is false, ends it without a trace.
    pub async fn keep<S, E>(&self, path: &StoragePath, contents: S, limit: u64, replaces: bool) -> Result<u64, Failure>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
    {
        let partial = path
            .parent()
            .join(&format!(
                "{UPLOADING}{}-{}.partial",
                laravel::now().timestamp().as_second(),
                laravel::str::random(12).to_lowercase()
            ))
            .ok_or_else(|| lang::get!("It stopped without saying why."))?;
        let kept = match self.receive_stream(&partial, contents, limit).await {
            Ok(size) => self.put_in_place(&partial, path, replaces).await.map(|()| size),
            Err(failure) => Err(failure),
        };

        if kept.is_err() {
            // There may be nothing to delete, and the reason above matters more...
            let _ = run(self.browse(["deletefile", "--", &self.at(&partial)]).envs(SKIP_TRASH)).await;
        }

        kept
    }

    pub async fn delete_file(&self, path: &StoragePath) -> Result<(), Failure> {
        run(self.browse(["deletefile", "--", &self.at(path)]).forever()).await?;

        Ok(())
    }

    pub async fn make_folder(&self, path: &StoragePath) -> Result<(), Failure> {
        run(self.browse(["mkdir", "--", &self.at(path)]).forever()).await?;

        Ok(())
    }

    pub async fn delete_folder(&self, path: &StoragePath) -> Result<(), Failure> {
        run(self.browse(["purge", "--", &self.at(path)]).forever()).await?;

        Ok(())
    }

    /// Gives a file that arrived whole its name, unless something took that name meanwhile and mustn't be replaced.
    /// `rclone` looks once more as it moves the file, which leaves it where it was when the name was taken.
    async fn put_in_place(&self, partial: &StoragePath, path: &StoragePath, replaces: bool) -> Result<(), Failure> {
        let taken = || {
            let name = path.name().unwrap_or_default();
            Failure::Refused(lang::get!("There's already something called :name here.", name = name))
        };

        if replaces {
            run(self.browse(["moveto", "--", &self.at(partial), &self.at(path)])).await?;
            return Ok(());
        }
        if self.entry(path).await?.is_some() {
            return Err(taken());
        }

        let (from, to) = (self.at(partial), self.at(path));
        run(self.browse(["moveto", "--ignore-existing", "--", &from, &to])).await?;

        match self.entry(partial).await? {
            Some(_) => Err(taken()),
            None => Ok(()),
        }
    }

    async fn receive_stream<S, E>(&self, partial: &StoragePath, mut contents: S, limit: u64) -> Result<u64, Failure>
    where
        S: Stream<Item = Result<Bytes, E>> + Unpin,
    {
        let mut rclone = self
            .piped(["rcat", "--", &self.at(partial)])
            .stdin(Stdio::piped())
            .spawn()
            .map_err(not_started)?;
        let mut input = rclone
            .stdin
            .take()
            .ok_or_else(|| lang::get!("It stopped without saying why."))?;
        let errors = read_errors(rclone.stderr.take());
        let mut received = 0;

        loop {
            // A browser that sends nothing for long has gone, and mustn't keep the upload open...
            let piece = match tokio::time::timeout(IDLE_LIMIT, contents.next()).await {
                Ok(Some(Ok(piece))) => piece,
                Ok(None) => break,
                Ok(Some(Err(_))) | Err(_) => return Err(Failure::Refused(lang::get!("The upload was interrupted."))),
            };
            received += piece.len() as u64;

            if received > limit {
                return Err(Failure::Refused(too_large(limit)));
            }
            // A closed input means that `rclone` stopped, which says why below...
            if input.write_all(&piece).await.is_err() {
                break;
            }
        }

        drop(input);
        let ended = rclone.wait().await.map_err(|error| error.to_string())?;

        match ended.success() {
            true => Ok(received),
            false => Err(explain(&errors.await.unwrap_or_default()).into()),
        }
    }

    fn browse<const N: usize>(&self, arguments: [&str; N]) -> Process {
        self.rclone(arguments).envs(BROWSING)
    }

    /// `rclone` with its errors to read, for what streams through it. It stops when this is dropped.
    fn piped<const N: usize>(&self, arguments: [&str; N]) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(arguments)
            .envs(OPTIONS)
            .envs(BROWSING)
            .env("RCLONE_CONFIG", self.config.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        command
    }

    fn at(&self, path: &StoragePath) -> String {
        match path.is_root() {
            true => self.root.clone(),
            false => self.path(&path.to_string()),
        }
    }
}

/// Says how large a file may be at most, such as "The file is larger than 1 GB."
pub fn too_large(limit: u64) -> String {
    const MB: u64 = 1024 * 1024;
    let size = match limit % (1024 * MB) {
        0 => format!("{} GB", limit / (1024 * MB)),
        _ => format!("{} MB", limit / MB),
    };

    lang::get!("The file is larger than :size.", size = size)
}

/// What `rclone` told, or `None` when nothing is at the path, which only its exit code says at the level that
/// it logs at.
fn told<T: DeserializeOwned>(result: ProcessResult) -> Result<Option<T>, String> {
    match result.exit_code() {
        Some(0) => serde_json::from_slice(result.output_bytes())
            .map(Some)
            .map_err(|error| error.to_string()),
        Some(3 | 4) => Ok(None),
        _ => Err(explain(&result.error_output())),
    }
}

fn not_started(error: io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => not_installed(),
        _ => error.to_string(),
    }
}

fn not_installed() -> String {
    lang::get!("rclone isn't installed on the computer Layer8 runs on.")
}

/// Reads what `rclone` complains about while it runs, so that it never waits for someone to read it.
fn read_errors(errors: Option<ChildStderr>) -> JoinHandle<String> {
    task::spawn(async move {
        let mut read = Vec::new();

        if let Some(mut errors) = errors {
            let _ = errors.read_to_end(&mut read).await;
        }

        String::from_utf8_lossy(&read).into_owned()
    })
}
