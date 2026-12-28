use laravel::db::{self, col};
use laravel::model::{model, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::{EntityKey, EntityType};

const CERTIFICATE_WARN_DAYS: i64 = 14;

/// After a pause this long, Layer8 or its computer was off, and what was read before may be out of date.
const STALE_AFTER_MINUTES: i64 = 5;

/// Something that is checked every minute: a part of the inventory, or an address that someone added.
#[model]
pub struct Monitor {
    pub id: u64,
    pub subdomain_id: Option<u64>,
    pub compute_node_id: Option<u64>,
    pub data_store_id: Option<u64>,
    /// What an address is called that isn't a part of the inventory.
    pub name: Option<String>,
    /// What is checked, or `None` to go by what the inventory knows.
    pub address: Option<String>,
    #[default]
    pub is_paused: bool,
    #[default]
    pub status: MonitorStatus,
    /// What a site answers although it works, when that isn't a page.
    pub usual_status: Option<u16>,
    pub changed_at: Option<Timestamp>,
    pub checked_at: Option<Timestamp>,
    /// When it first failed in a row of failures.
    pub failing_since: Option<Timestamp>,
    pub failure: Option<String>,
    pub response_ms: Option<i32>,
    pub certificate_expires_at: Option<Timestamp>,
    /// The expiry of the certificate that people were warned about.
    pub certificate_announced: Option<Timestamp>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum MonitorStatus {
    /// It never worked while it was checked, so it may not be meant to.
    #[default]
    Pending,
    Up,
    Down,
}

/// How often something was checked and failed within an hour, with the sum of its response times.
#[model]
pub struct MonitorHour {
    pub id: u64,
    pub monitor_id: u64,
    pub hour: Timestamp,
    pub checks: i32,
    pub failures: i32,
    pub response_ms: i64,
}

#[model]
pub struct Outage {
    pub id: u64,
    pub monitor_id: u64,
    pub reason: String,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    #[default]
    pub is_announced: bool,
    #[default]
    #[serde(skip)]
    pub tracks_delivery: bool,
    #[default]
    pub is_end_announced: bool,
    /// Whether it began in a maintenance window.
    #[default]
    pub is_planned: bool,
}

impl Monitor {
    pub fn entity(&self) -> Option<EntityKey> {
        [
            (EntityType::Subdomain, self.subdomain_id),
            (EntityType::ComputeNode, self.compute_node_id),
            (EntityType::DataStore, self.data_store_id),
        ]
        .into_iter()
        .find_map(|(entity_type, id)| Some(entity_type.key(id?)))
    }

    /// Whether a site works that answers like this. Asking for a login is fine, and so is what it
    /// answered from the start, because an API may not have a page at its address. A page that is
    /// suddenly gone isn't: that's what a proxy answers when the app behind it stopped.
    pub fn accepts(&self, status: u16) -> bool {
        status < 400
            || matches!(status, 401 | 403 | 429)
            || self.usual_status == Some(status)
            || (self.status == MonitorStatus::Pending && status < 500)
    }

    pub fn was_checked_recently(&self, now: Timestamp) -> bool {
        self.checked_at
            .is_some_and(|checked_at| checked_at + STALE_AFTER_MINUTES.minutes() > now)
    }

    /// When its certificate expires, if that's soon. Certificates are renewed long before this, so one
    /// is only left this short when that failed.
    pub fn expiring_certificate(&self, now: Timestamp) -> Option<Timestamp> {
        self.certificate_expires_at
            .filter(|expiry| *expiry <= now + (CERTIFICATE_WARN_DAYS * 24).hours())
    }

    /// Forgets how it did, because something else is checked from now on.
    pub async fn start_over(&mut self) -> laravel::Result<()> {
        update!(self {
            status: MonitorStatus::Pending,
            usual_status: None,
            changed_at: None,
            checked_at: None,
            failing_since: None,
            failure: None,
            response_ms: None,
            certificate_expires_at: None,
            certificate_announced: None,
        })
        .await?;
        MonitorHour::query()
            .filter(MonitorHour::monitor_id.eq(self.id))
            .delete()
            .await?;
        Outage::query().filter(Outage::monitor_id.eq(self.id)).delete().await?;

        Ok(())
    }
}

impl MonitorHour {
    /// Counts a check, which has a response time unless it failed.
    pub async fn count(monitor_id: u64, now: Timestamp, response_ms: Option<i32>) -> laravel::Result<()> {
        let failures = i32::from(response_ms.is_none());
        let response_ms = i64::from(response_ms.unwrap_or_default());

        db::table("monitor_hours")
            .upsert(
                db::values! {
                    monitor_id: monitor_id,
                    hour: start_of_hour(now)?,
                    checks: 1,
                    failures: failures,
                    response_ms: response_ms,
                },
                ["monitor_id", "hour"],
                db::values! {
                    checks: col("monitor_hours.checks") + 1,
                    failures: col("monitor_hours.failures") + db::excluded("failures"),
                    response_ms: col("monitor_hours.response_ms") + db::excluded("response_ms"),
                },
            )
            .await?;

        Ok(())
    }
}

pub fn start_of_hour(moment: Timestamp) -> laravel::Result<Timestamp> {
    let second = moment.as_second();

    Ok(Timestamp::from_second(second - second.rem_euclid(3600))?)
}
