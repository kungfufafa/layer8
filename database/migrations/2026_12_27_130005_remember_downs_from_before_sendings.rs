//! Records `AlertSending` rows for open outages announced before `alert_sendings` existed.

use laravel::crypt;
use laravel::db::{self, Transaction, col, values};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde_json::json;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_column("outages", "down_before_sendings").await? {
        remember_downs().await?;
        tx.schema()
            .alter("outages", |table| {
                table.drop_column("down_before_sendings");
            })
            .await?;
    }

    if tx.schema().has_column("outages", "tracks_delivery").await? {
        tx.schema()
            .alter("outages", |table| {
                table.drop_column("tracks_delivery");
            })
            .await?;
    }

    Ok(())
}

async fn remember_downs() -> laravel::Result<()> {
    let channels: Vec<(u64, Timestamp)> = db::table("notification_channels")
        .select(["id", "sent_at"])
        .filter(col("is_paused").eq(false) & col("failure").is_null() & col("sent_at").is_not_null())
        .get()
        .await?;
    let recent = laravel::now().timestamp() - 24.hours();
    let outages: Vec<(u64, u64, Timestamp)> = db::table("outages")
        .select(["id", "monitor_id", "started_at"])
        .filter(col("down_before_sendings").eq(true) & col("is_end_announced").eq(false))
        .filter(col("ended_at").is_null() | col("ended_at").gt(recent))
        .get()
        .await?;
    if outages.is_empty() || channels.is_empty() {
        return Ok(());
    }

    let payload = crypt::encrypt_string(
        &json!({
            "kind": "down",
            "name": "",
            "reason": "",
            "items": [],
            "place": null,
            "since": null,
            "until": null,
            "link": "/monitors",
        })
        .to_string(),
    )?;

    for (id, monitor_id, started_at) in outages {
        let down = format!("down:{id}");
        let monitor = format!("monitor:{monitor_id}");
        let sendings = db::table("alert_sendings");
        if sendings.clone().filter(col("subjects").json_contains(&down)).exists().await? {
            continue;
        }

        let rows: Vec<_> = channels
            .iter()
            .filter(|(_, sent_at)| *sent_at >= started_at)
            .map(|(channel_id, sent_at)| {
                values! {
                    notification_channel_id: *channel_id,
                    payload: &payload,
                    subjects: json!([down, monitor]),
                    lasts: true,
                    state: "sent",
                    attempts: 1,
                    next_try_at: *sent_at,
                    sent_at: *sent_at,
                    created_at: *sent_at,
                }
            })
            .collect();
        for batch in rows.chunks(500) {
            sendings.clone().insert(batch.to_vec()).await?;
        }
    }

    Ok(())
}
