use laravel::crypt;
use laravel::db::Json;
use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::Alert;

/// An alert on its way to one channel. Every channel gets one of its own, so that a channel that fails is
/// tried again without the others hearing it twice.
#[model]
pub struct AlertSending {
    pub id: u64,
    pub notification_channel_id: u64,
    /// The alert as JSON, encrypted, because what failed elsewhere may say more than it should.
    #[serde(skip)]
    pub payload: String,
    /// What it says is true, such as `down:12`, so that it's dropped once none of that is true anymore.
    pub subjects: Json<Vec<String>>,
    /// Tried every hour after its first four tries while what it says is true, because it's about something that
    /// lasts. Without subjects it's about something that happened once, which four tries are enough for.
    #[default]
    pub lasts: bool,
    pub state: SendingState,
    /// The tries so far, counted when one starts, so that a try that a dead process cut off counts too.
    #[default]
    pub attempts: i32,
    /// When it may be tried, the first time or again.
    pub next_try_at: Timestamp,
    /// When a job was queued for this try, which the queue may not have taken.
    pub dispatched_at: Option<Timestamp>,
    pub claimed_at: Option<Timestamp>,
    /// Who is sending it now, which no other process can take over until its time is up.
    pub claim: Option<String>,
    pub sent_at: Option<Timestamp>,
    /// Why the latest try failed, in Layer8's own words.
    pub failure: Option<String>,
    pub created_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum SendingState {
    Queued,
    Sending,
    Sent,
    Failed,
    /// What it said stopped being true before it arrived, or its channel was paused.
    Dropped,
}

impl AlertSending {
    pub fn alert(&self) -> laravel::Result<Alert> {
        Ok(serde_json::from_str(&crypt::decrypt_string(&self.payload)?)?)
    }
}
