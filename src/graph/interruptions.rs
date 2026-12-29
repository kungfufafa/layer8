use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::graph::Graph;
use crate::models::{ComputeNode, EntityType, Heartbeat, Lifecycle, Process, Source, SyncFailure};

/// Everything is read each hour, so by now it went wrong a few times in a row.
const UNREAD_AFTER_HOURS: i64 = 3;

/// Something that keeps Layer8 from staying up to date, so that what it shows can be old.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Interruption<'a> {
    #[serde(flatten)]
    pub part: Part<'a>,
    /// When it last worked, or `None` when it never did.
    pub since: Option<Timestamp>,
}

/// What Layer8 needs to stay up to date.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Part<'a> {
    Process {
        process: Process,
    },
    Account {
        id: u64,
        name: &'a str,
        source: Source,
        failure: Option<SyncFailure>,
    },
    Server {
        id: u64,
        name: &'a str,
        failure: Option<SyncFailure>,
    },
}

impl Interruption<'_> {
    /// What the page knows it by: `process:worker`, `linked_account:2`, or the key of the server.
    pub fn key(&self) -> String {
        match self.part {
            Part::Process { process } => match process {
                Process::Scheduler => "process:scheduler".to_owned(),
                Process::Worker => "process:worker".to_owned(),
                Process::Web => "process:web".to_owned(),
                Process::Copier => "process:copier".to_owned(),
            },
            Part::Account { id, .. } => format!("linked_account:{id}"),
            Part::Server { id, .. } => EntityType::ComputeNode.key(id).to_string(),
        }
    }
}

impl Graph {
    pub fn interruptions(&self) -> Vec<Interruption<'_>> {
        let processes = Process::stopped(&self.heartbeats)
            .into_iter()
            .map(|process| Interruption {
                part: Part::Process { process },
                since: self.heartbeat(process).map(|heartbeat| heartbeat.beat_at),
            });
        let accounts = self
            .accounts
            .iter()
            .filter(|account| self.is_unread(account.synced_at, account.failure))
            .map(|account| Interruption {
                part: Part::Account {
                    id: account.id,
                    name: &account.name,
                    source: account.source,
                    failure: account.failure,
                },
                since: account.synced_at,
            });
        let servers = self
            .connections
            .iter()
            .filter(|connection| self.is_unread(connection.read_at, connection.failure))
            .filter_map(|connection| {
                let server = self.find::<ComputeNode>(connection.compute_node_id)?;

                (server.lifecycle != Lifecycle::Decommissioned).then_some(Interruption {
                    part: Part::Server {
                        id: server.id,
                        name: &server.name,
                        failure: connection.failure,
                    },
                    since: connection.read_at,
                })
            });

        processes.chain(accounts).chain(servers).collect()
    }

    /// Whether the scheduler had the time to read everything again since it started.
    pub fn is_caught_up(&self) -> bool {
        self.scheduled_since().is_some_and(|since| since < unread_point())
    }

    /// Since when the scheduler runs without a break, or `None` when it doesn't.
    pub(super) fn scheduled_since(&self) -> Option<Timestamp> {
        self.heartbeat(Process::Scheduler)
            .filter(|heartbeat| heartbeat.is_recent())
            .map(|heartbeat| heartbeat.running_since)
    }

    fn heartbeat(&self, process: Process) -> Option<&Heartbeat> {
        self.heartbeats.iter().find(|heartbeat| heartbeat.process == process)
    }

    fn is_unread(&self, read_at: Option<Timestamp>, failure: Option<SyncFailure>) -> bool {
        match failure {
            // Trying again doesn't solve these...
            Some(SyncFailure::Unauthorized | SyncFailure::Untrusted) => true,
            Some(SyncFailure::Unreachable | SyncFailure::Unexpected) | None => {
                self.is_caught_up() && read_at.is_none_or(|read_at| read_at < unread_point())
            }
        }
    }
}

fn unread_point() -> Timestamp {
    (laravel::now() - UNREAD_AFTER_HOURS.hours()).timestamp()
}
