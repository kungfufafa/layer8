//! What someone may see in Renewals at the moment their calendar program asks, as all-day events on the days that
//! things expire. Costs, renewal links, and logins stay in Layer8.

use laravel::lang;
use laravel::model::{create, update};
use laravel::prelude::route;
use laravel::time::civil::Date;
use laravel::url;

use crate::graph::Graph;
use crate::http::handlers::calendar;
use crate::models::{CalendarFeed, Change, ChangeAction, Clearance, Lifecycle, ServiceKind, User};
use crate::support::ics;
use crate::support::tokens::{hash_token, random_token};

/// Something that expires, as one event.
struct Renewal {
    /// Stays the same for the same item, so that a calendar moves the event when the date changes.
    uid: String,
    on: Date,
    summary: String,
    auto_renew: Option<bool>,
}

/// Gives someone an address of their own, in place of the one they had, which only this answer shows.
pub async fn issue_calendar_feed(user: &User) -> laravel::Result<String> {
    let token = random_token()?;
    let is_new = CalendarFeed::query()
        .filter(CalendarFeed::user_id.eq(user.id))
        .first()
        .await?
        .is_none();

    CalendarFeed::update_or_create(
        CalendarFeed::user_id.eq(user.id),
        create!(CalendarFeed {
            user_id: user.id,
            token_hash: hash_token(&token),
            created_at: laravel::now().timestamp(),
            read_at: None,
        }),
    )
    .await?;
    let summary = match is_new {
        true => lang::get!("A calendar address was made for :name.", name = user.name),
        false => lang::get!(
            "A new calendar address of :name replaced the old one.",
            name = user.name
        ),
    };
    Change::record_about(user, ChangeAction::Grant, summary).await?;

    route!(calendar::show, token = &token)
}

/// The address stops working, and nothing tells it apart from one that never did.
pub async fn revoke_calendar_feed(user: &User) -> laravel::Result<()> {
    let taken = CalendarFeed::query()
        .filter(CalendarFeed::user_id.eq(user.id))
        .delete()
        .await?;

    if taken > 0 {
        let summary = lang::get!("The calendar address of :name was taken back.", name = user.name);
        Change::record_about(user, ChangeAction::Revoke, summary).await?;
    }

    Ok(())
}

/// Whose calendar an address opens, which nobody's does once it was replaced, taken back, or its person removed.
pub async fn open_calendar_feed(token: &str) -> laravel::Result<Option<User>> {
    let Some(mut feed) = CalendarFeed::query()
        .filter(CalendarFeed::token_hash.eq(hash_token(token)))
        .first()
        .await?
    else {
        return Ok(None);
    };

    update!(feed {
        read_at: laravel::now().timestamp()
    })
    .await?;

    User::find(feed.user_id).await
}

pub async fn renewal_calendar(user: &User) -> laravel::Result<String> {
    let graph = Graph::load_for(&Clearance::of(user).await?).await?;
    let link = url::to("/renewals").to_string();
    let host = ::url::Url::parse(&url::to("/").to_string())?
        .host_str()
        .unwrap_or("layer8")
        .to_owned();
    let stamp = laravel::now().timestamp().strftime("%Y%m%dT%H%M%SZ").to_string();
    let mut calendar = ics::Calendar::default();

    calendar
        .raw("BEGIN", "VCALENDAR")
        .raw("VERSION", "2.0")
        .raw("PRODID", "-//Layer8//Renewals//EN")
        .raw("CALSCALE", "GREGORIAN")
        .raw("METHOD", "PUBLISH")
        .text("X-WR-CALNAME", &lang::get!("Layer8 renewals"));

    for renewal in renewals(&graph) {
        let description = match renewal.auto_renew {
            Some(true) => format!("{}\n{link}", lang::get!("It renews itself.")),
            Some(false) => format!("{}\n{link}", lang::get!("It doesn't renew itself.")),
            None => link.clone(),
        };

        calendar
            .raw("BEGIN", "VEVENT")
            .raw("UID", &format!("{}@{host}", renewal.uid))
            .raw("DTSTAMP", &stamp)
            .raw("DTSTART;VALUE=DATE", &renewal.on.strftime("%Y%m%d").to_string())
            .raw(
                "DTEND;VALUE=DATE",
                &renewal.on.tomorrow()?.strftime("%Y%m%d").to_string(),
            )
            .text("SUMMARY", &renewal.summary)
            .text("DESCRIPTION", &description)
            .raw("URL", &link)
            .raw("TRANSP", "TRANSPARENT")
            .raw("END", "VEVENT");
    }

    calendar.raw("END", "VCALENDAR");

    Ok(calendar.finish())
}

/// Subscriptions, which include the domains that are registered, and certificates, of those in use.
fn renewals(graph: &Graph) -> Vec<Renewal> {
    let subscriptions = graph.running_subscriptions().filter_map(|subscription| {
        let name = graph.label(subscription.into());

        Some(Renewal {
            uid: format!("subscription-{}", subscription.id),
            on: subscription.expires_on?,
            summary: match subscription.service_kind {
                ServiceKind::Domain => lang::get!("The domain :name expires", name = name),
                _ => lang::get!(":name expires", name = name),
            },
            auto_renew: subscription.auto_renew,
        })
    });
    let paths = graph.paths();
    let certificates = graph
        .certificates
        .iter()
        .filter(|certificate| certificate.lifecycle != Lifecycle::Decommissioned)
        .filter_map(|certificate| {
            Some(Renewal {
                uid: format!("certificate-{}", certificate.id),
                on: graph.certificate_expiry(certificate, &paths).expires_on?,
                summary: lang::get!(
                    "The SSL certificate of :name expires",
                    name = graph.label(certificate.into())
                ),
                auto_renew: certificate.auto_renew,
            })
        });

    subscriptions.chain(certificates).collect()
}
