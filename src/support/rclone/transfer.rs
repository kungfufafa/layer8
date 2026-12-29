//! Copies files from one place to another in one run of `rclone`, which reads the settings of both from one file.

use std::collections::{BTreeMap, VecDeque};
use std::fs;

use laravel::lang;
use laravel::prelude::*;
use laravel::process::{Chunks, Process, ProcessResult, RunningProcess};
use laravel::stream::StreamExt;
use serde::Deserialize;
use tempfile::NamedTempFile;

use super::{OPTIONS, Sections, StoragePath, joined, program, remote_name, section, sections};
use crate::support::ssh::private_file;

/// How the places of each side are renamed in the shared settings, so that two places of one name stay two.
const SOURCE: &str = "layer8-from-";
const TARGET: &str = "layer8-to-";

/// What a copy leaves out: links on a server and shortcuts at Google can lead into a folder that the person
/// mustn't see.
const COPYING: [(&str, &str); 2] = [
    ("RCLONE_SFTP_SKIP_LINKS", "true"),
    ("RCLONE_DRIVE_SKIP_SHORTCUTS", "true"),
];

/// Two places, read from one settings file for as long as this isn't dropped.
pub struct Pair {
    program: String,
    config: NamedTempFile,
    from: String,
    to: String,
}

/// A side of a copy: its settings, where it's looked through, and the folder there.
pub struct Side<'a> {
    pub config: &'a str,
    pub root: &'a str,
    pub folder: &'a StoragePath,
}

/// A copy while `rclone` runs it.
pub struct Copying {
    process: RunningProcess,
    chunks: Chunks,
    unread: Vec<u8>,
    said: VecDeque<Said>,
    /// The list of files, which `rclone` reads while it runs.
    _list: NamedTempFile,
}

/// What `rclone` said while it copied.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Progress(Stats),
    /// A file arrived, by its path below the source folder.
    Copied(String),
    /// Something failed, a file by its path when it's about one.
    Failed {
        file: Option<String>,
        message: String,
    },
}

/// How far a copy is, as `rclone` counts.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Stats {
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub transfers: u64,
    #[serde(default)]
    pub speed: f64,
    /// The files on their way, which leave a part behind when the copy stops.
    #[serde(default)]
    pub transferring: Vec<InFlight>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct InFlight {
    pub name: String,
}

#[derive(Deserialize)]
struct Line {
    level: String,
    #[serde(default)]
    msg: String,
    object: Option<String>,
    stats: Option<Stats>,
}

impl Pair {
    /// Both places in one file, the second renamed where a name is in both.
    pub fn open(source: &str, target: &str) -> laravel::Result<Self> {
        let unreadable = || laravel::Error::msg(lang::get!("These settings couldn't be read."));
        let (from, to) = (
            remote_name(source).ok_or_else(unreadable)?,
            remote_name(target).ok_or_else(unreadable)?,
        );
        let mut both = renamed(&sections(source), SOURCE);
        both.extend(renamed(&sections(target), TARGET));

        Ok(Self {
            program: program(),
            config: private_file(&written(&both))?,
            from: format!("{SOURCE}{from}"),
            to: format!("{TARGET}{to}"),
        })
    }

    /// Copies the files on the list, by their paths below the source folder, into the target folder. Files that
    /// are there already stay unless `replaces`.
    pub fn copy(
        &self,
        source: Side,
        target: Side,
        files: &[String],
        replaces: bool,
        partial_suffix: &str,
    ) -> laravel::Result<Copying> {
        let list = private_file(&format!("{}\n", files.join("\n")))?;
        let list_path = list.path().display().to_string();
        let (from, to) = (self.at(&self.from, &source), self.at(&self.to, &target));
        let mut arguments = vec![
            self.program.as_str(),
            "copy",
            "--files-from-raw",
            &list_path,
            "--use-json-log",
            "--log-level",
            "INFO",
            "--stats",
            "2s",
            "--stats-log-level",
            "NOTICE",
            "--partial-suffix",
            partial_suffix,
        ];
        if !replaces {
            arguments.push("--ignore-existing");
        }
        arguments.extend(["--", &from, &to]);

        let mut process = Process::new(arguments)
            .envs(OPTIONS)
            .envs(COPYING)
            .env("RCLONE_CONFIG", self.config.path().display().to_string())
            .forever()
            .quietly()
            .start()?;

        Ok(Copying {
            chunks: process.chunks(),
            process,
            unread: Vec::new(),
            said: VecDeque::new(),
            _list: list,
        })
    }

    /// The settings of each side as `rclone` left them, because it renews logins there.
    pub fn configs(&self) -> laravel::Result<(String, String)> {
        let left = sections(&fs::read_to_string(self.config.path())?);

        Ok((written(&restored(&left, SOURCE)), written(&restored(&left, TARGET))))
    }

    fn at(&self, name: &str, side: &Side) -> String {
        let root = format!("{name}:{}", side.root);

        match side.folder.is_root() {
            true => root,
            false => joined(&root, &side.folder.to_string()),
        }
    }
}

impl Copying {
    /// What `rclone` says next, or `None` once it ended. Nothing is lost when this is dropped before it's ready.
    pub async fn next(&mut self) -> Option<Said> {
        loop {
            if let Some(said) = self.said.pop_front() {
                return Some(said);
            }

            // A chunk may end within a line, or within a letter of a name...
            match self.chunks.next().await {
                Some(output) => self.unread.extend_from_slice(output.bytes()),
                None if self.unread.is_empty() => return None,
                None => self.unread.push(b'\n'),
            }
            while let Some(end) = self.unread.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = self.unread.drain(..=end).collect();
                self.said.extend(understood(&String::from_utf8_lossy(&line)));
            }
        }
    }

    /// Waits until `rclone` ends by itself.
    pub async fn ended(self) -> laravel::Result<ProcessResult> {
        self.process.wait().await
    }

    /// Ends `rclone`, which leaves the files that were on their way as parts at the target.
    pub async fn stop(self) -> laravel::Result<ProcessResult> {
        self.process.stop(5.seconds()).await
    }
}

/// What a line of the log of `rclone` says. A line that isn't JSON is about a failure before logging started.
fn understood(line: &str) -> Option<Said> {
    let line = line.trim();

    if line.is_empty() {
        return None;
    }

    let Ok(told) = serde_json::from_str::<Line>(line) else {
        return Some(Said::Failed {
            file: None,
            message: line.to_owned(),
        });
    };

    match (told.stats, told.level.as_str()) {
        (Some(stats), _) => Some(Said::Progress(stats)),
        (None, "error" | "critical" | "fatal") => Some(Said::Failed {
            file: told.object,
            message: told.msg,
        }),
        (None, _) if told.msg.contains("Copied (") => told.object.map(Said::Copied),
        _ => None,
    }
}

/// The places with the prefix in front of their names, also where one builds on another.
fn renamed(sections: &Sections, prefix: &str) -> Sections {
    let rename = |name: &str| sections.contains_key(name).then(|| format!("{prefix}{name}"));

    sections
        .iter()
        .map(|(name, settings)| (format!("{prefix}{name}"), referring(settings, &rename)))
        .collect()
}

/// The places of one side as they were named before.
fn restored(sections: &Sections, prefix: &str) -> Sections {
    let rename = |name: &str| name.strip_prefix(prefix).map(str::to_owned);

    sections
        .iter()
        .filter_map(|(name, settings)| Some((rename(name)?, referring(settings, &rename))))
        .collect()
}

/// Settings with the places that they build on renamed: `remote` names one, and `upstreams` several.
fn referring(
    settings: &BTreeMap<String, String>,
    rename: &impl Fn(&str) -> Option<String>,
) -> BTreeMap<String, String> {
    let renamed = |reference: &str| {
        let (label, place) = match reference.split_once('=') {
            Some((label, place)) if !label.contains(':') => (format!("{label}="), place),
            _ => (String::new(), reference),
        };

        match place
            .split_once(':')
            .and_then(|(name, rest)| Some((rename(name)?, rest)))
        {
            Some((name, rest)) => format!("{label}{name}:{rest}"),
            None => reference.to_owned(),
        }
    };

    settings
        .iter()
        .map(|(key, value)| {
            let value = match key.as_str() {
                "remote" => renamed(value),
                "upstreams" => value.split_whitespace().map(renamed).collect::<Vec<_>>().join(" "),
                _ => value.clone(),
            };

            (key.clone(), value)
        })
        .collect()
}

fn written(sections: &Sections) -> String {
    sections
        .iter()
        .map(|(name, settings)| {
            let settings: Vec<(&str, &str)> = settings
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();

            section(name, &settings)
        })
        .collect::<Vec<_>>()
        .join("\n")
}
