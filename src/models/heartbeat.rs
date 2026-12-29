use laravel::model::{create, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

/// Without a sign of life for this long, a process has stopped. Restarting it takes less.
const STOPPED_AFTER_MINUTES: i64 = 5;

/// The last sign of life of a process, which every one of them gives each minute.
#[model]
pub struct Heartbeat {
    pub id: u64,
    pub process: Process,
    /// Since when it runs without a break. It can't tell what happened before that.
    pub running_since: Timestamp,
    pub beat_at: Timestamp,
}

/// What has to keep running for Layer8 to stay up to date.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Process {
    Scheduler,
    Worker,
    Web,
    /// The worker of copies between storages, which a large copy keeps busy for hours.
    Copier,
}

impl Heartbeat {
    pub async fn record(process: Process) -> laravel::Result<()> {
        let now = laravel::now().timestamp();
        let known = Self::query().filter(Self::process.eq(process)).first().await?;
        let running_since = known
            .filter(Self::is_recent)
            .map_or(now, |heartbeat| heartbeat.running_since);

        Self::update_or_create(
            Self::process.eq(process),
            create!(Self {
                running_since,
                beat_at: now,
                ..
            }),
        )
        .await?;

        Ok(())
    }

    pub fn is_recent(&self) -> bool {
        self.beat_at > stopping_point()
    }
}

impl Process {
    /// What runs it, after the name of the program.
    pub fn command(self) -> &'static str {
        match self {
            Self::Scheduler => "schedule:work",
            Self::Worker => "queue:work",
            Self::Web => "serve",
            Self::Copier => "queue:work --queue=copies",
        }
    }

    /// Whether one of them has been running for long enough to tell which others don't. All of them are silent
    /// at first when the computer was off.
    pub fn has_witness(heartbeats: &[Heartbeat]) -> bool {
        heartbeats
            .iter()
            .any(|heartbeat| heartbeat.is_recent() && heartbeat.running_since <= stopping_point())
    }

    /// The ones that stopped or never ran. The worker of copies came later than the others, and only counts once it
    /// ran, so that an update doesn't call one missing that nobody set up yet. A copy that waits for it says so.
    pub fn stopped(heartbeats: &[Heartbeat]) -> Vec<Self> {
        let has_witness = Self::has_witness(heartbeats);
        let beat = |process: Self| heartbeats.iter().find(|heartbeat| heartbeat.process == process);
        let is_expected = |process: Self| process != Self::Copier || beat(process).is_some();

        [Self::Scheduler, Self::Worker, Self::Web, Self::Copier]
            .into_iter()
            .filter(|process| has_witness && is_expected(*process))
            .filter(|process| !beat(*process).is_some_and(Heartbeat::is_recent))
            .collect()
    }
}

fn stopping_point() -> Timestamp {
    (laravel::now() - STOPPED_AFTER_MINUTES.minutes()).timestamp()
}
