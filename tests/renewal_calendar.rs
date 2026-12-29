use std::collections::BTreeSet;

use app::models::{
    CalendarFeed, Certificate, Change, ChangeAction, Client, EntityKey, Hop, HopCategory, HopListener, Ip, Project,
    ServiceKind, SubjectType, Subscription, User,
};
use app::testing::{stored_sessions, with_stored_sessions};
use ical::IcalParser;
use ical::parser::ical::component::IcalEvent;
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;

fn at(time: &str) -> Timestamp {
    time.parse().expect("the time is valid")
}

fn on(date: &str) -> Date {
    date.parse().expect("the date is valid")
}

/// The address that is answered once, without its host.
fn path_in(text: &str) -> String {
    let address = regex::Regex::new(r"calendar\.ics(?:\?|\\u003f)token=([A-Za-z0-9_-]{43})").expect("a valid pattern");
    let token = address.captures(text).expect("the address is answered")[1].to_owned();

    format!("/calendar.ics?token={token}")
}

/// Makes someone's address, and returns it as the answer to making it holds it.
async fn make_address(app: &Application, user: &User) -> String {
    let made = app.post("/calendar-feed").acting_as(user).await;
    made.assert_ok().assert_header("cache-control", "no-store");

    path_in(made.json()["url"].as_str().expect("the address"))
}

/// What a calendar program reads, with what it may not get: a session or a cookie.
async fn read(app: &Application, path: &str) -> TestResponse {
    let calendar = app.get(path).await;
    calendar.assert_header_missing("set-cookie");

    calendar
}

fn events(text: &str) -> Vec<IcalEvent> {
    let calendar = IcalParser::new(text.as_bytes())
        .next()
        .expect("a calendar")
        .expect("a calendar that the parser reads");

    calendar.events
}

fn property<'a>(event: &'a IcalEvent, name: &str) -> &'a ical::property::Property {
    event
        .properties
        .iter()
        .find(|property| property.name == name)
        .unwrap_or_else(|| panic!("{name} in {event:?}"))
}

fn value<'a>(event: &'a IcalEvent, name: &str) -> &'a str {
    property(event, name).value.as_deref().unwrap_or_default()
}

fn uids(text: &str) -> BTreeSet<String> {
    events(text)
        .iter()
        .map(|event| value(event, "UID").to_owned())
        .collect()
}

async fn subscription(name: &str, expires_on: &str) -> laravel::Result<Subscription> {
    create!(Subscription {
        service_kind: ServiceKind::Domain,
        plan_name: name,
        expires_on: on(expires_on),
    })
    .await
}

/// A client with a project that holds one subscription.
async fn client_with(admin: &User, app: &Application, name: &str) -> laravel::Result<(Client, Subscription)> {
    let client = create!(Client { name }).await?;
    let project = create!(Project {
        client: &client,
        name: format!("{name} web")
    })
    .await?;
    let domain = subscription(&format!("{}.example", name.to_lowercase()), "2027-01-10").await?;
    app.post("/project-assignments")
        .acting_as(admin)
        .json(json!({ "project_id": project.id, "entities": [EntityKey::from(&domain)] }))
        .await
        .assert_redirect();

    Ok((client, domain))
}

async fn limit(app: &Application, admin: &User, user: &User, client: &Client) {
    app.put(format!("/users/{}/access", user.id))
        .acting_as(admin)
        .json(json!({ "sees_all_clients": false, "client_ids": [client.id] }))
        .await
        .assert_redirect();
}

#[laravel::test]
async fn an_address_is_shown_once_kept_as_a_hash_and_replaced(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    subscription("toko.example", "2027-01-10").await?;

    let first = make_address(&app, &viewer).await;
    let token = first.trim_start_matches("/calendar.ics?token=");
    let feed = CalendarFeed::query().first_or_fail().await?;
    assert_eq!(feed.user_id, viewer.id);
    assert_eq!(feed.token_hash.len(), 64);
    assert_ne!(feed.token_hash, token);
    assert!(!app.get("/renewals").acting_as(&viewer).await.text().contains(token));

    let calendar = read(&app, &first).await;
    calendar
        .assert_ok()
        .assert_header("content-type", "text/calendar; charset=utf-8")
        .assert_header_contains("cache-control", "no-store");
    assert_eq!(events(&calendar.text()).len(), 1);
    assert!(CalendarFeed::query().first_or_fail().await?.read_at.is_some());

    let second = make_address(&app, &viewer).await;
    assert_ne!(first, second);
    read(&app, &first).await.assert_not_found();
    read(&app, &second).await.assert_ok();
    assert_eq!(CalendarFeed::query().count().await?, 1);

    Ok(())
}

#[laravel::test(app = with_stored_sessions)]
async fn an_address_never_rests_in_a_session(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let made = app.post("/calendar-feed").acting_as(&viewer).await;
    let path = path_in(made.json()["url"].as_str().expect("the address"));
    let token = path.trim_start_matches("/calendar.ics?token=");

    let sessions = stored_sessions().await?;
    assert!(!sessions.is_empty(), "the requests kept no session to look into");
    for payload in sessions {
        assert!(!payload.contains(token), "the address rests in a session: {payload}");
    }

    Ok(())
}

#[laravel::test(app = with_stored_sessions)]
async fn a_guest_session_does_not_keep_a_query_token(app: Application) -> laravel::Result<()> {
    let _user = User::factory().create().await?;
    let secret = "l8_rahasia_intended_987654321";
    app.get(format!("/renewals?token={secret}")).await.assert_redirect();

    let sessions = stored_sessions().await?;
    assert!(!sessions.is_empty(), "the guest visit kept no session to look into");
    for payload in sessions {
        assert!(!payload.contains(secret), "a query token rests in a session: {payload}");
    }

    Ok(())
}

#[laravel::test]
async fn making_and_taking_back_an_address_is_in_the_history_with_its_author(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;

    make_address(&app, &viewer).await;
    make_address(&app, &viewer).await;
    app.delete("/calendar-feed").acting_as(&viewer).await.assert_redirect();
    app.delete("/calendar-feed").acting_as(&viewer).await.assert_redirect();
    make_address(&app, &viewer).await;
    app.delete(format!("/users/{}/calendar-feed", viewer.id))
        .acting_as(&admin)
        .await
        .assert_redirect();

    let changes = Change::query()
        .filter(Change::subject_type.eq(SubjectType::User) & Change::subject_id.eq(viewer.id))
        .order_by(Change::id)
        .get()
        .await?;
    let told: Vec<(ChangeAction, String, &str)> = changes
        .iter()
        .map(|change| {
            (
                change.action,
                change.summary.replace(&viewer.name, "NAME"),
                change.changed_by.as_str(),
            )
        })
        .collect();
    let (own, theirs) = (viewer.name.as_str(), admin.name.as_str());
    assert_eq!(
        told,
        [
            (
                ChangeAction::Grant,
                "Alamat kalender dibuat untuk NAME.".to_owned(),
                own
            ),
            (
                ChangeAction::Grant,
                "Alamat kalender NAME diganti dengan yang baru.".to_owned(),
                own
            ),
            (ChangeAction::Revoke, "Alamat kalender NAME dicabut.".to_owned(), own),
            (
                ChangeAction::Grant,
                "Alamat kalender dibuat untuk NAME.".to_owned(),
                own
            ),
            (ChangeAction::Revoke, "Alamat kalender NAME dicabut.".to_owned(), theirs),
        ]
    );

    Ok(())
}

#[laravel::test]
async fn a_wrong_a_taken_back_and_a_removed_persons_address_answer_alike(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let wrong = read(&app, "/calendar.ics?token=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA").await;
    wrong.assert_not_found();
    let answer = |response: &TestResponse| {
        let mut headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .filter(|(name, _)| !["date", "x-request-id", "x-ratelimit-remaining"].contains(&name.as_str()))
            .map(|(name, value)| (name.to_string(), value.to_str().unwrap_or_default().to_owned()))
            .collect();
        headers.sort();

        (response.status(), headers, response.text())
    };

    assert_eq!(answer(&read(&app, "/calendar.ics").await), answer(&wrong));

    let own = make_address(&app, &viewer).await;
    app.delete("/calendar-feed").acting_as(&viewer).await.assert_redirect();
    assert_eq!(answer(&read(&app, &own).await), answer(&wrong));

    let taken = make_address(&app, &viewer).await;
    app.delete(format!("/users/{}/calendar-feed", viewer.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    assert_eq!(answer(&read(&app, &taken).await), answer(&wrong));

    let removed = make_address(&app, &viewer).await;
    app.delete(format!("/users/{}", viewer.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    assert_eq!(answer(&read(&app, &removed).await), answer(&wrong));
    assert_eq!(CalendarFeed::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn the_calendar_shows_what_its_person_may_see_when_it_is_read(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let (alfa, alfa_domain) = client_with(&admin, &app, "Alfa").await?;
    let (beta, beta_domain) = client_with(&admin, &app, "Beta").await?;
    limit(&app, &admin, &viewer, &alfa).await;
    let path = make_address(&app, &viewer).await;
    // A test request acts as the user it's given, so they are read again after their access changed...
    let seen_on_page = async || -> laravel::Result<BTreeSet<String>> {
        let viewer = User::find_or_fail(viewer.id).await?;
        let seen = std::cell::RefCell::new(BTreeSet::new());
        app.get("/renewals")
            .acting_as(&viewer)
            .await
            .assert_inertia()
            .satisfies("subscriptions", |subscriptions: Vec<serde_json::Value>| {
                seen.borrow_mut().extend(
                    subscriptions
                        .iter()
                        .map(|subscription| format!("subscription-{}@localhost", subscription["id"])),
                );
                true
            });

        Ok(seen.into_inner())
    };

    let shown = uids(&read(&app, &path).await.text());
    assert_eq!(
        shown,
        BTreeSet::from([format!("subscription-{}@localhost", alfa_domain.id)])
    );
    assert_eq!(shown, seen_on_page().await?);

    limit(&app, &admin, &viewer, &beta).await;
    let shown = uids(&read(&app, &path).await.text());
    assert_eq!(
        shown,
        BTreeSet::from([format!("subscription-{}@localhost", beta_domain.id)])
    );
    assert_eq!(shown, seen_on_page().await?);

    let everything = uids(&read(&app, &make_address(&app, &admin).await).await.text());
    assert_eq!(everything.len(), 2);

    Ok(())
}

#[laravel::test]
async fn hidden_items_leave_no_trace_in_a_limited_calendar(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2026-12-27T05:00:00Z"));
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let (alfa, _) = client_with(&admin, &app, "Alfa").await?;
    let (_, mut beta_domain) = client_with(&admin, &app, "Beta").await?;
    let hop = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    let ip = create!(Ip { address: "192.0.2.10" }).await?;
    let listener = create!(HopListener {
        hop: &hop,
        ip: &ip,
        port: 443u16
    })
    .await?;
    let mut certificate = create!(Certificate {
        listener: &listener,
        hostnames: "kasir.example",
        expires_at: on("2027-02-28"),
    })
    .await?;
    limit(&app, &admin, &viewer, &alfa).await;
    let path = make_address(&app, &viewer).await;
    let before = read(&app, &path).await.text();
    assert_eq!(events(&before).len(), 1);

    update!(beta_domain {
        plan_name: "lain.example",
        expires_on: on("2027-03-01"),
        auto_renew: true,
    })
    .await?;
    update!(certificate {
        hostnames: "rahasia.example",
        expires_at: on("2027-01-05"),
        auto_renew: true,
    })
    .await?;
    client_with(&admin, &app, "Gamma").await?;

    assert_eq!(read(&app, &path).await.text(), before);

    Ok(())
}

/// The sequences of what people and an admin do with addresses, which a few seeds make up.
fn steps(mut seed: u64) -> impl Iterator<Item = (usize, usize)> {
    std::iter::repeat_with(move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;

        ((seed % 4) as usize, (seed >> 8) as usize % 2)
    })
    .take(16)
}

#[laravel::test]
async fn an_address_opens_a_calendar_only_while_it_is_its_persons_latest(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    for seed in [7, 1_234_567, 987_654_321] {
        let people = [
            User::factory().viewer().create().await?,
            User::factory().editor().create().await?,
        ];
        let mut removed = [false; 2];
        // The rule: an address opens a calendar while it's the latest that its person made, nobody took it back,
        // and its person is still there.
        let mut latest: [Option<String>; 2] = [None, None];
        let mut made = Vec::new();

        for (action, who) in steps(seed) {
            if removed[who] {
                continue;
            }
            let person = &people[who];
            match action {
                0 => {
                    let path = make_address(&app, person).await;
                    latest[who] = Some(path.clone());
                    made.push(path);
                }
                1 => {
                    app.delete("/calendar-feed").acting_as(person).await.assert_redirect();
                    latest[who] = None;
                }
                2 => {
                    app.delete(format!("/users/{}/calendar-feed", person.id))
                        .acting_as(&admin)
                        .await
                        .assert_redirect();
                    latest[who] = None;
                }
                _ => {
                    app.delete(format!("/users/{}", person.id))
                        .acting_as(&admin)
                        .await
                        .assert_redirect();
                    removed[who] = true;
                    latest[who] = None;
                }
            }

            app.travel(1.minutes());
            for path in &made {
                let opens = latest.contains(&Some(path.clone()));
                assert_eq!(
                    read(&app, path).await.status().as_u16(),
                    if opens { 200 } else { 404 },
                    "seed {seed}, after action {action} of person {who}: {path}"
                );
            }
        }
    }

    Ok(())
}

#[laravel::test]
async fn events_are_all_day_with_stable_ids_and_without_costs_or_logins(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-27T05:00:00Z"));
    let name = "Toko, Maju; Baru\\Lama\nCabang 🟢 Surabaya dengan nama yang sangat panjang sekali sampai harus dilipat";
    let domain = create!(Subscription {
        service_kind: ServiceKind::Domain,
        plan_name: name,
        expires_on: on("2027-01-10"),
        auto_renew: true,
        price: laravel::numeric::Decimal::from(150_000),
        currency: "IDR",
        renewal_url: "https://registrar.example/renew?login=secret-login",
    })
    .await?;
    let hop = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    let ip = create!(Ip { address: "192.0.2.10" }).await?;
    let listener = create!(HopListener {
        hop: &hop,
        ip: &ip,
        port: 443u16
    })
    .await?;
    let certificate = create!(Certificate {
        listener: &listener,
        hostnames: "kasir.example",
        expires_at: on("2027-02-28"),
        auto_renew: false,
    })
    .await?;

    let text = read(&app, &make_address(&app, &admin).await).await.text();

    assert!(text.ends_with("END:VCALENDAR\r\n"));
    for line in text.split_terminator("\r\n") {
        assert!(line.len() <= 75, "{line:?} is {} octets", line.len());
        assert!(!line.contains('\n') && !line.contains('\r'), "{line:?}");
    }
    for hidden in ["150000", "IDR", "registrar.example", "secret-login"] {
        assert!(!text.contains(hidden), "{hidden} is in the calendar");
    }

    let events = events(&text);
    let [subscription, certificate_event] = &events[..] else {
        panic!("two events: {events:?}");
    };
    assert_eq!(
        value(subscription, "UID"),
        format!("subscription-{}@localhost", domain.id)
    );
    assert_eq!(
        value(certificate_event, "UID"),
        format!("certificate-{}@localhost", certificate.id)
    );
    let date = property(subscription, "DTSTART");
    assert_eq!(date.params, Some(vec![("VALUE".to_owned(), vec!["DATE".to_owned()])]));
    assert_eq!(date.value.as_deref(), Some("20270110"));
    assert_eq!(value(subscription, "DTEND"), "20270111");
    assert_eq!(value(subscription, "DTSTAMP"), "20261227T050000Z");
    assert_eq!(value(certificate_event, "DTSTART"), "20270228");
    assert_eq!(value(certificate_event, "DTEND"), "20270301");

    // The parser unfolds lines but leaves the escapes as they are...
    let link = laravel::url::to("/renewals").to_string();
    assert_eq!(
        value(subscription, "SUMMARY"),
        "Domain Toko\\, Maju\\; Baru\\\\Lama\\nCabang 🟢 Surabaya dengan nama yang sangat panjang sekali sampai harus dilipat habis"
    );
    assert_eq!(
        value(subscription, "DESCRIPTION"),
        format!("Diperpanjang otomatis.\\n{link}")
    );
    assert_eq!(value(subscription, "URL"), link);
    assert_eq!(
        value(certificate_event, "SUMMARY"),
        "Sertifikat SSL kasir.example habis"
    );
    assert_eq!(
        value(certificate_event, "DESCRIPTION"),
        format!("Tidak diperpanjang otomatis.\\n{link}")
    );

    Ok(())
}

#[laravel::test]
async fn a_space_or_a_tab_never_ends_a_folded_line() {
    for gap in [" ", "\t"] {
        let mut calendar = app::support::ics::Calendar::default();
        let words = ["kata"; 60].join(gap);
        calendar.text("SUMMARY", &words);
        let text = calendar.finish();

        for line in text.split_terminator("\r\n") {
            assert!(!line.ends_with([' ', '\t']), "{line:?}");
        }
        let unfolded = text.strip_suffix("\r\n").expect("a line").replace("\r\n ", "");
        assert_eq!(unfolded, format!("SUMMARY:{words}"));
    }
}

#[laravel::test]
async fn reading_calendars_is_rate_limited(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let path = make_address(&app, &viewer).await;

    for _ in 0..30 {
        read(&app, "/calendar.ics?token=wrong").await.assert_not_found();
    }

    read(&app, &path).await.assert_status(429);

    Ok(())
}

#[laravel::test]
async fn only_an_admin_sees_who_has_an_address(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    make_address(&app, &viewer).await;

    app.get("/renewals")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("calendar_feeds", 1)
        .equals("calendar_feeds.0.user_id", viewer.id)
        .equals("calendar_feed", serde_json::Value::Null);
    app.get("/renewals")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("calendar_feeds", 0)
        .has("calendar_feed.created_at")
        .missing("calendar_feed.token_hash");
    app.delete(format!("/users/{}/calendar-feed", viewer.id))
        .acting_as(&viewer)
        .await
        .assert_forbidden();

    Ok(())
}
