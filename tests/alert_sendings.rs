//! How long an alert waits for a channel that can't be reached: as long as what it says is true, and not a minute
//! longer. Each history runs the scheduler minute by minute or hour by hour, as the schedule does, and holds what
//! Telegram or a webhook took against what is true when it comes back.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use app::actions::{check_monitors, hand_out_due, relate, send_alerts};
use app::models::{
    AlertSending, Announcement, Client, ComputeCategory, ComputeNode, DnsRecord, Domain, MaintenanceWindow,
    NotificationChannel, Outage, Project, RelationType, SendingState, ServiceKind, Subdomain, Subscription, User,
};
use laravel::http::client::{self, HttpFake};
use laravel::model::{create, update};
use laravel::queue;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

const TELEGRAM: &str = "api.telegram.org/*";
const SHOP: &str = "shop.example.com";
const SOON: &str = "2027-01-10";
const LATER: &str = "2028-06-01";

fn at(time: &str) -> Timestamp {
    time.parse().expect("the time is valid")
}

fn on(date: &str) -> Date {
    date.parse().expect("the date is valid")
}

async fn add_telegram(app: &Application, admin: &User) -> laravel::Result<NotificationChannel> {
    let _http = client::fake().with(
        TELEGRAM,
        json!({ "ok": true, "result": { "id": -100200, "title": "Infra", "type": "supergroup" } }),
    );
    app.post("/notification-channels")
        .json(
            json!({ "name": "Grup infra", "token": "123456:very-secret", "chat_id": "-100200", "is_silent": false,
            "timezone": "Asia/Jakarta", "down_message": "MATI {nama}", "up_message": "NYALA {nama}",
            "certificate_message": "SSL {nama}", "problem_message": "MASALAH {nama}" }),
        )
        .acting_as(admin)
        .await
        .assert_valid(&[]);

    NotificationChannel::query().first_or_fail().await
}

async fn shop() -> laravel::Result<Subdomain> {
    let subdomain = create!(Subdomain { hostname: SHOP }).await?;
    create!(DnsRecord {
        subdomain_id: subdomain.id,
        record_type: "A",
        target: "192.0.2.10",
    })
    .await?;

    Ok(subdomain)
}

async fn subscription(name: &str) -> laravel::Result<Subscription> {
    create!(Subscription {
        service_kind: ServiceKind::Domain,
        plan_name: name,
        expires_on: on(SOON),
    })
    .await
}

/// The shop answering with `site`, and Telegram taking everything, or nothing.
fn world(site: u16, is_telegram_up: bool) -> HttpFake {
    let http = client::fake().with(SHOP, site);
    match is_telegram_up {
        true => http.with(TELEGRAM, json!({ "ok": true, "result": {} })),
        false => http.with(
            TELEGRAM,
            client::response()
                .status(502)
                .json(json!({ "ok": false, "error_code": 502, "description": "Bad Gateway" })),
        ),
    }
}

/// Checks and tells once a step, as the schedule does, and returns what Telegram took.
async fn run(
    app: &Application,
    steps: usize,
    step: i64,
    site: u16,
    is_telegram_up: bool,
) -> laravel::Result<Vec<String>> {
    let http = world(site, is_telegram_up);
    for _ in 0..steps {
        check_monitors().await?;
        send_alerts().await?;
        app.travel(step.minutes());
    }

    Ok(match is_telegram_up {
        true => told(&http),
        false => Vec::new(),
    })
}

fn told(http: &HttpFake) -> Vec<String> {
    http.sent()
        .iter()
        .filter(|request| request.url().ends_with("/sendMessage"))
        .map(|request| request.data()["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// Pauses or resumes a channel, and returns what Telegram took meanwhile.
async fn pause(app: &Application, channel: &NotificationChannel, is_paused: bool) -> laravel::Result<Vec<String>> {
    let admin = User::factory().create().await?;
    let http = world(200, true);
    let path = format!("/notification-channels/{}/pause", channel.id);
    let response = match is_paused {
        true => app.post(&path).acting_as(&admin).await,
        false => app.delete(&path).acting_as(&admin).await,
    };
    response.assert_redirect();

    Ok(told(&http))
}

const MINUTE: i64 = 1;
const HOUR: i64 = 60;

async fn states() -> laravel::Result<Vec<(SendingState, i32)>> {
    Ok(AlertSending::query()
        .order_by(AlertSending::id)
        .get()
        .await?
        .iter()
        .map(|sending| (sending.state, sending.attempts))
        .collect())
}

#[laravel::test]
async fn a_problem_reaches_telegram_that_was_away_for_25_minutes(app: Application) -> laravel::Result<()> {
    add_telegram(&app, &User::factory().create().await?).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    subscription("alfa.example").await?;

    run(&app, 25, MINUTE, 200, false).await?;
    let heard = run(&app, 3, HOUR, 200, true).await?;

    assert_eq!(heard, ["MASALAH alfa.example"]);
    assert_eq!(states().await?, [(SendingState::Sent, 5)]);

    Ok(())
}

#[laravel::test]
async fn a_problem_reaches_telegram_that_was_away_for_a_day(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    add_telegram(&app, &admin).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    subscription("alfa.example").await?;

    run(&app, 30, MINUTE, 200, false).await?;
    run(&app, 24, HOUR, 200, false).await?;
    let [(state, attempts)] = states().await?.try_into().expect("one sending");
    assert_eq!(state, SendingState::Queued);
    assert!(attempts > 20, "{attempts} tries in a day");
    app.get("/monitors")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("channels.0.failing_since", "2026-12-24T03:00:00Z");

    let heard = run(&app, 2, HOUR, 200, true).await?;
    assert_eq!(heard, ["MASALAH alfa.example"]);
    assert_eq!(states().await?[0].0, SendingState::Sent);

    Ok(())
}

#[laravel::test]
async fn a_site_that_went_down_and_up_while_telegram_was_away_is_never_told(app: Application) -> laravel::Result<()> {
    add_telegram(&app, &User::factory().create().await?).await?;
    shop().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;

    for (minutes, step) in [(25, MINUTE), (24, HOUR)] {
        run(&app, 5, MINUTE, 502, false).await?;
        run(&app, minutes, step, 200, false).await?;
        let heard = run(&app, 3, HOUR, 200, true).await?;

        assert_eq!(
            heard,
            Vec::<String>::new(),
            "away for {minutes} steps of {step} minutes"
        );
    }
    assert!(states().await?.iter().all(|(state, _)| *state == SendingState::Dropped));

    Ok(())
}

#[laravel::test]
async fn a_chat_that_heard_down_hears_up_although_it_was_away_when_it_came_back(
    app: Application,
) -> laravel::Result<()> {
    add_telegram(&app, &User::factory().create().await?).await?;
    shop().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));

    let mut heard = run(&app, 1, MINUTE, 200, true).await?;
    heard.extend(run(&app, 5, MINUTE, 502, true).await?);
    run(&app, 5, MINUTE, 502, false).await?;
    run(&app, 24, HOUR, 200, false).await?;
    heard.extend(run(&app, 2, HOUR, 200, true).await?);

    assert_eq!(heard, ["MATI shop.example.com", "NYALA shop.example.com"]);

    Ok(())
}

#[laravel::test]
async fn the_last_word_about_a_site_that_is_up_is_that_it_is_up(app: Application) -> laravel::Result<()> {
    add_telegram(&app, &User::factory().create().await?).await?;
    shop().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));

    let mut heard = run(&app, 1, MINUTE, 200, true).await?;
    heard.extend(run(&app, 5, MINUTE, 502, true).await?);
    // Up, down, and up again, while Telegram is away...
    run(&app, 3, MINUTE, 200, false).await?;
    run(&app, 5, MINUTE, 502, false).await?;
    run(&app, 25, MINUTE, 200, false).await?;
    heard.extend(run(&app, 3, HOUR, 200, true).await?);

    assert_eq!(heard, ["MATI shop.example.com", "NYALA shop.example.com"]);
    assert_eq!(Outage::query().count().await?, 2);

    Ok(())
}

#[laravel::test]
async fn a_site_that_is_still_down_when_telegram_is_back_is_told_down_once(app: Application) -> laravel::Result<()> {
    add_telegram(&app, &User::factory().create().await?).await?;
    shop().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;

    run(&app, 30, MINUTE, 502, false).await?;
    let heard = run(&app, 4, HOUR, 502, true).await?;

    assert_eq!(heard, ["MATI shop.example.com"]);

    Ok(())
}

#[laravel::test]
async fn a_problem_solved_while_its_alert_waited_is_never_told(app: Application) -> laravel::Result<()> {
    add_telegram(&app, &User::factory().create().await?).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let mut domain = subscription("alfa.example").await?;

    run(&app, 3, MINUTE, 200, false).await?;
    update!(domain { expires_on: on(LATER) }).await?;
    run(&app, 1, MINUTE, 200, false).await?;
    let heard = run(&app, 3, HOUR, 200, true).await?;

    assert_eq!(heard, Vec::<String>::new());
    assert_eq!(states().await?[0].0, SendingState::Dropped);

    Ok(())
}

#[laravel::test]
async fn a_problem_that_came_back_while_its_alert_waited_is_told_once(app: Application) -> laravel::Result<()> {
    add_telegram(&app, &User::factory().create().await?).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let mut domain = subscription("alfa.example").await?;

    run(&app, 3, MINUTE, 200, false).await?;
    update!(domain { expires_on: on(LATER) }).await?;
    run(&app, 1, MINUTE, 200, false).await?;
    update!(domain { expires_on: on(SOON) }).await?;
    run(&app, 3, MINUTE, 200, false).await?;
    let heard = run(&app, 3, HOUR, 200, true).await?;

    assert_eq!(heard, ["MASALAH alfa.example"]);

    Ok(())
}

/// An installation from before sendings that already told its chat about a problem that lasts.
#[laravel::test]
async fn a_problem_told_before_the_upgrade_is_not_told_again(app: Application) -> laravel::Result<()> {
    add_telegram(&app, &User::factory().create().await?).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let domain = subscription("alfa.example").await?;
    create!(Announcement {
        subject: format!("subscription:{}:{SOON}", domain.id),
        stage: "warning",
    })
    .await?;

    let heard = run(&app, 5, MINUTE, 200, true).await?;

    assert_eq!(heard, Vec::<String>::new());
    assert_eq!(AlertSending::query().count().await?, 0);

    Ok(())
}

/// An installation from before sendings that told its chat that the shop is down hears that it's up again,
/// although no sending remembers telling it.
#[laravel::test]
async fn a_site_down_before_the_upgrade_is_told_up_after_it(app: Application) -> laravel::Result<()> {
    add_telegram(&app, &User::factory().create().await?).await?;
    shop().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, false).await?;
    run(&app, 5, MINUTE, 502, false).await?;
    assert_eq!(Outage::query().count().await?, 1);
    AlertSending::query().filter(AlertSending::id.gt(0)).delete().await?;
    let mut legacy = Outage::query().first_or_fail().await?;
    update!(legacy { tracks_delivery: false }).await?;

    let heard = run(&app, 3, MINUTE, 200, true).await?;

    assert_eq!(heard, ["NYALA shop.example.com"]);

    Ok(())
}

/// What a webhook was sent, by the id of its sending.
#[derive(Clone)]
struct Receiver {
    port: u16,
    heard: Arc<Mutex<Vec<u64>>>,
}

impl Receiver {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
        let receiver = Self {
            port: listener.local_addr().expect("an address").port(),
            heard: Arc::default(),
        };
        let serving = receiver.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serving.clone().answer(stream));
            }
        });

        receiver
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/hook", self.port)
    }

    fn heard(&self) -> Vec<u64> {
        self.heard.lock().expect("what was heard").clone()
    }

    async fn answer(self, stream: TcpStream) {
        let (reader, mut writer) = stream.into_split();
        let mut reader = BufReader::new(reader);
        let mut line = String::new();
        let mut headers = BTreeMap::new();
        reader.read_line(&mut line).await.expect("a request line");
        loop {
            line.clear();
            reader.read_line(&mut line).await.expect("a header");
            let Some((name, value)) = line.trim_end().split_once(':') else {
                break;
            };
            headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
        }
        let length = headers
            .get("content-length")
            .map_or(0, |length| length.parse().expect("a length"));
        let mut body = vec![0; length];
        reader.read_exact(&mut body).await.expect("the body");
        let delivery = headers["x-layer8-delivery"].parse().expect("a sending's id");
        self.heard.lock().expect("what was heard").push(delivery);
        let reply = "HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
        writer.write_all(reply.as_bytes()).await.expect("the answer is written");
    }
}

async fn add_webhook(app: &Application, admin: &User, url: &str) -> laravel::Result<NotificationChannel> {
    app.post("/notification-channels")
        .json(json!({ "name": "n8n", "kind": "webhook", "timezone": "Asia/Jakarta", "url": url }))
        .acting_as(admin)
        .await
        .assert_valid(&[]);

    NotificationChannel::query()
        .filter(NotificationChannel::name.eq("n8n"))
        .first_or_fail()
        .await
}

/// What a worker left when it was killed while sending goes out once after its only channel was paused for a
/// day and resumed, because it's still true.
#[laravel::test]
async fn what_waited_for_a_paused_channel_goes_out_once_when_it_resumes(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let receiver = Receiver::start().await;
    let webhook = add_webhook(&app, &admin, &receiver.url()).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    subscription("alfa.example").await?;
    let queue = queue::fake();
    send_alerts().await?;
    let mut sending = AlertSending::query().first_or_fail().await?;
    update!(sending {
        state: SendingState::Sending,
        claim: "dead",
        claimed_at: laravel::now().timestamp(),
        attempts: 1,
    })
    .await?;

    app.post(format!("/notification-channels/{}/pause", webhook.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    for _ in 0..3 {
        app.travel(8.hours());
        send_alerts().await?;
    }
    assert_eq!(receiver.heard(), Vec::<u64>::new());
    drop(queue);
    app.delete(format!("/notification-channels/{}/pause", webhook.id))
        .acting_as(&admin)
        .await
        .assert_redirect();
    for _ in 0..3 {
        send_alerts().await?;
        app.travel(3.minutes());
    }

    assert_eq!(receiver.heard(), [sending.id]);
    assert_eq!(states().await?, [(SendingState::Sent, 2)]);

    Ok(())
}

/// A chat that was paused hears once what began meanwhile and is still true, and nothing that began and ended
/// meanwhile, also not while Telegram takes everything.
#[laravel::test]
async fn a_resumed_chat_hears_what_began_meanwhile_and_is_still_true(app: Application) -> laravel::Result<()> {
    let telegram = add_telegram(&app, &User::factory().create().await?).await?;
    shop().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    run(&app, 1, MINUTE, 200, true).await?;
    pause(&app, &telegram, true).await?;

    subscription("beta.example").await?;
    let mut heard = run(&app, 5, MINUTE, 502, true).await?;
    let mut gamma = subscription("gamma.example").await?;
    heard.extend(run(&app, 1, MINUTE, 502, true).await?);
    update!(gamma { expires_on: on(LATER) }).await?;
    heard.extend(run(&app, 24, HOUR, 502, true).await?);
    assert_eq!(heard, Vec::<String>::new());

    heard.extend(pause(&app, &telegram, false).await?);
    heard.extend(run(&app, 3, HOUR, 502, true).await?);

    assert_eq!(heard, ["MASALAH beta.example", "MATI shop.example.com"]);
    assert_eq!(
        states().await?.iter().map(|(state, _)| *state).collect::<Vec<_>>(),
        [SendingState::Sent, SendingState::Sent, SendingState::Dropped]
    );

    Ok(())
}

/// A chat that heard that the shop is down, and was paused while it came back, hears that it's up once it's
/// resumed. One that was paused while the shop went down and came back hears nothing about it.
#[laravel::test]
async fn a_resumed_chat_hears_the_last_word_about_a_site(app: Application) -> laravel::Result<()> {
    let telegram = add_telegram(&app, &User::factory().create().await?).await?;
    shop().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let mut heard = run(&app, 1, MINUTE, 200, true).await?;
    heard.extend(run(&app, 5, MINUTE, 502, true).await?);

    pause(&app, &telegram, true).await?;
    heard.extend(run(&app, 30, MINUTE, 200, true).await?);
    heard.extend(pause(&app, &telegram, false).await?);
    heard.extend(run(&app, 3, MINUTE, 200, true).await?);
    assert_eq!(heard, ["MATI shop.example.com", "NYALA shop.example.com"]);

    pause(&app, &telegram, true).await?;
    run(&app, 5, MINUTE, 502, true).await?;
    run(&app, 30, MINUTE, 200, true).await?;
    let after = [
        pause(&app, &telegram, false).await?,
        run(&app, 3, HOUR, 200, true).await?,
    ]
    .concat();
    assert_eq!(after, Vec::<String>::new());

    Ok(())
}

/// A worker that takes nothing, and a new alert every minute, don't keep the scheduler from taking over.
#[laravel::test]
async fn the_scheduler_takes_over_although_new_alerts_keep_coming(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let receiver = Receiver::start().await;
    add_webhook(&app, &admin, &receiver.url()).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let _queue = queue::fake();

    for minute in 0..15 {
        subscription(&format!("domain-{minute}.example")).await?;
        send_alerts().await?;
        app.travel(1.minutes());
        if minute == 2 {
            assert_eq!(receiver.heard().len(), 0, "the queue had less than 2 minutes");
        }
    }

    let first = AlertSending::query().first_or_fail().await?;
    assert_eq!(receiver.heard().first(), Some(&first.id));
    assert!(receiver.heard().len() >= 12, "{} of 15 arrived", receiver.heard().len());

    Ok(())
}

#[derive(Clone, Debug)]
struct Heard {
    event: String,
    items: Vec<String>,
}

#[derive(Clone)]
struct Inbox {
    port: u16,
    heard: Arc<Mutex<Vec<Heard>>>,
}

impl Inbox {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
        let inbox = Self {
            port: listener.local_addr().expect("an address").port(),
            heard: Arc::default(),
        };
        let serving = inbox.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serving.clone().answer(stream));
            }
        });
        inbox
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/hook", self.port)
    }

    fn heard(&self) -> Vec<Heard> {
        self.heard.lock().expect("what was heard").clone()
    }

    async fn answer(self, stream: TcpStream) {
        let (reader, mut writer) = stream.into_split();
        let mut reader = BufReader::new(reader);
        let mut line = String::new();
        let mut headers = BTreeMap::new();
        if reader.read_line(&mut line).await.is_err() {
            return;
        }
        loop {
            line.clear();
            if reader.read_line(&mut line).await.is_err() {
                return;
            }
            let Some((name, value)) = line.trim_end().split_once(':') else {
                break;
            };
            headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
        }
        let length = headers
            .get("content-length")
            .map_or(0, |length| length.parse().unwrap_or(0));
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).await.is_err() {
            return;
        }
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let items = body["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item["subject"].as_str().map(str::to_owned))
            .collect();
        self.heard.lock().expect("what was heard").push(Heard {
            event: body["event"].as_str().unwrap_or_default().to_owned(),
            items,
        });
        let reply = "HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
        writer.write_all(reply.as_bytes()).await.expect("the answer is written");
    }
}

async fn add_inbox(app: &Application, admin: &User, name: &str, url: &str) -> laravel::Result<NotificationChannel> {
    app.post("/notification-channels")
        .json(json!({ "name": name, "kind": "webhook", "timezone": "Asia/Jakarta", "url": url }))
        .acting_as(admin)
        .await
        .assert_valid(&[]);

    NotificationChannel::query()
        .filter(NotificationChannel::name.eq(name))
        .first_or_fail()
        .await
}

async fn shop_on_a_server(hostname: &str, address: &str) -> laravel::Result<(ComputeNode, Subdomain)> {
    let client = Client::query()
        .first()
        .await?
        .unwrap_or(create!(Client { name: "Toko Maju" }).await?);
    let project = match Project::query().first().await? {
        Some(project) => project,
        None => {
            create!(Project {
                client: &client,
                name: "Toko Maju Web"
            })
            .await?
        }
    };
    let server = match ComputeNode::query().first().await? {
        Some(server) => server,
        None => {
            let server = create!(ComputeNode {
                name: "vps-toko-maju",
                category: ComputeCategory::Host,
                attributes: json!({ "recorded_public_ip": address }),
            })
            .await?;
            relate(&server, RelationType::BelongsToProject, &project).await?;
            server
        }
    };
    let domain = create!(Domain { name: hostname }).await?;
    relate(&domain, RelationType::BelongsToProject, &project).await?;
    let subdomain = create!(Subdomain {
        hostname,
        domain: &domain
    })
    .await?;
    create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: address,
    })
    .await?;

    Ok((server, subdomain))
}

fn sites(first: u16, second: u16, ports: &[u16]) -> HttpFake {
    client::fake()
        .with("satu.example.com", first)
        .with("dua.example.com", second)
        .allow_stray_requests(
            ports
                .iter()
                .map(|port| format!("http://127.0.0.1:{port}/*"))
                .collect::<Vec<_>>(),
        )
}

async fn watch_sites(app: &Application, minutes: usize, first: u16, second: u16, ports: &[u16]) -> laravel::Result<()> {
    let _http = sites(first, second, ports);
    for _ in 0..minutes {
        check_monitors().await?;
        send_alerts().await?;
        app.travel(1.minutes());
    }
    Ok(())
}

async fn mute_server(app: &Application, admin: &User, server: &ComputeNode) -> laravel::Result<()> {
    app.post("/maintenance-windows")
        .json(json!({
            "reason": "Ganti disk",
            "compute_node_id": server.id,
            "ends_at": laravel::now().timestamp() + 2.hours(),
        }))
        .acting_as(admin)
        .await
        .assert_valid(&[]);
    Ok(())
}

fn last_words(heard: &[Heard]) -> BTreeMap<String, String> {
    let mut last = BTreeMap::new();
    for message in heard {
        if message.event == "down" || message.event == "up" {
            for item in &message.items {
                last.insert(item.clone(), message.event.clone());
            }
        }
    }
    last
}

#[laravel::test]
async fn a_channel_hears_up_only_for_the_sites_it_was_told_went_down(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let (server, site1) = shop_on_a_server("satu.example.com", "192.0.2.10").await?;
    let (_, site2) = shop_on_a_server("dua.example.com", "192.0.2.10").await?;
    let first = Inbox::start().await;
    let second = Inbox::start().await;
    add_inbox(&app, &admin, "lama", &first.url()).await?;
    let ports = [first.port, second.port];
    let key1 = format!("subdomain:{}", site1.id);
    let key2 = format!("subdomain:{}", site2.id);

    watch_sites(&app, 1, 200, 200, &ports).await?;
    watch_sites(&app, 4, 502, 200, &ports).await?;
    mute_server(&app, &admin, &server).await?;
    watch_sites(&app, 4, 502, 502, &ports).await?;
    watch_sites(&app, 3, 200, 200, &ports).await?;
    app.travel(2.hours());
    watch_sites(&app, 3, 200, 200, &ports).await?;
    let heard = first.heard();
    let ups: Vec<_> = heard.iter().filter(|message| message.event == "up").collect();
    assert_eq!(ups.len(), 1, "{heard:?}");
    assert_eq!(ups[0].items, vec![key1.clone()], "{heard:?}");
    assert!(!ups[0].items.contains(&key2), "{heard:?}");

    watch_sites(&app, 4, 502, 200, &ports).await?;
    add_inbox(&app, &admin, "baru", &second.url()).await?;
    watch_sites(&app, 4, 502, 502, &ports).await?;
    watch_sites(&app, 3, 200, 200, &ports).await?;
    let heard = second.heard();
    let ups: Vec<_> = heard.iter().filter(|message| message.event == "up").collect();
    assert_eq!(ups.len(), 1, "{heard:?}");
    assert_eq!(ups[0].items, vec![key2.clone()], "{heard:?}");
    assert!(!heard.iter().any(|message| message.items.contains(&key1)), "{heard:?}");

    Ok(())
}

#[laravel::test]
async fn cleanup_keeps_the_last_word_of_every_site_a_grouped_down_still_names(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let (server, _) = shop_on_a_server("satu.example.com", "192.0.2.10").await?;
    shop_on_a_server("dua.example.com", "192.0.2.10").await?;
    let inbox = Inbox::start().await;
    add_inbox(&app, &admin, "saluran", &inbox.url()).await?;
    let ports = [inbox.port];

    watch_sites(&app, 1, 200, 200, &ports).await?;
    watch_sites(&app, 4, 502, 502, &ports).await?;
    watch_sites(&app, 3, 200, 502, &ports).await?;
    assert_eq!(inbox.heard().len(), 2);

    app.travel((32 * 24).hours());
    hand_out_due().await?;
    mute_server(&app, &admin, &server).await?;
    watch_sites(&app, 4, 502, 502, &ports).await?;
    watch_sites(&app, 3, 200, 502, &ports).await?;
    app.travel(2.hours());
    watch_sites(&app, 3, 200, 502, &ports).await?;

    assert_eq!(inbox.heard().len(), 2, "{:?}", inbox.heard());
    Ok(())
}

#[laravel::test]
async fn a_pre_upgrade_outage_that_flaps_in_a_window_still_hears_up(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    shop().await?;
    add_telegram(&app, &admin).await?;
    run(&app, 1, MINUTE, 200, true).await?;
    run(&app, 5, MINUTE, 502, true).await?;
    AlertSending::query().filter(AlertSending::id.gt(0)).delete().await?;
    let mut legacy = Outage::query().first_or_fail().await?;
    update!(legacy { tracks_delivery: false }).await?;
    let server = ComputeNode::query().first().await?;
    if let Some(server) = server {
        mute_server(&app, &admin, &server).await?;
    } else {
        app.post("/maintenance-windows")
            .json(json!({ "reason": "Ganti disk", "everything": true, "ends_at": laravel::now().timestamp() + 2.hours() }))
            .acting_as(&admin)
            .await
            .assert_valid(&[]);
    }
    run(&app, 3, MINUTE, 200, true).await?;
    run(&app, 4, MINUTE, 502, true).await?;
    run(&app, 3, MINUTE, 200, true).await?;
    app.travel(2.hours());
    let heard = run(&app, 3, MINUTE, 200, true).await?;
    assert_eq!(heard, [UP]);

    Ok(())
}

const UP: &str = "NYALA shop.example.com";

#[laravel::test]
async fn generated_recoveries_name_exactly_the_sites_whose_last_word_is_down(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let (server, site1) = shop_on_a_server("satu.example.com", "192.0.2.10").await?;
    let (_, site2) = shop_on_a_server("dua.example.com", "192.0.2.10").await?;
    let keys = [format!("subdomain:{}", site1.id), format!("subdomain:{}", site2.id)];
    let first = Inbox::start().await;
    add_inbox(&app, &admin, "lama", &first.url()).await?;
    let mut inboxes = vec![first];
    watch_sites(&app, 1, 200, 200, &[inboxes[0].port]).await?;

    let mut dice = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = |count: usize| {
        dice ^= dice << 13;
        dice ^= dice >> 7;
        dice ^= dice << 17;
        usize::try_from(dice % count.max(1) as u64).unwrap_or_default()
    };
    let mut status = [200u16, 200u16];
    for step in 0..24 {
        match next(6) {
            0 => status[0] = if status[0] == 200 { 502 } else { 200 },
            1 => status[1] = if status[1] == 200 { 502 } else { 200 },
            2 => {
                mute_server(&app, &admin, &server).await?;
            }
            3 if inboxes.len() == 1 => {
                let extra = Inbox::start().await;
                add_inbox(&app, &admin, "baru", &extra.url()).await?;
                inboxes.push(extra);
            }
            4 => {
                app.travel((32 * 24).hours());
                hand_out_due().await?;
            }
            _ => {}
        }
        let ports: Vec<u16> = inboxes.iter().map(|inbox| inbox.port).collect();
        let before: Vec<_> = inboxes.iter().map(|inbox| last_words(&inbox.heard())).collect();
        let seen: Vec<usize> = inboxes.iter().map(|inbox| inbox.heard().len()).collect();
        watch_sites(&app, 4, status[0], status[1], &ports).await?;
        if MaintenanceWindow::query()
            .get()
            .await?
            .iter()
            .any(|window| window.is_open_at(laravel::now().timestamp()))
        {
            app.travel(2.hours());
            watch_sites(&app, 3, status[0], status[1], &ports).await?;
        }
        for (inbox, (prior, start)) in inboxes.iter().zip(before.iter().zip(seen)) {
            let heard = inbox.heard();
            let fresh = &heard[start..];
            for message in fresh.iter().filter(|message| message.event == "up") {
                assert!(
                    message
                        .items
                        .iter()
                        .all(|item| prior.get(item).is_some_and(|word| word == "down")),
                    "step {step}: up named a site whose last word was not down: {message:?} last {prior:?} keys {keys:?}"
                );
                let expected: BTreeSet<_> = keys
                    .iter()
                    .filter(|key| prior.get(*key).is_some_and(|word| word == "down"))
                    .filter(|key| {
                        if *key == &keys[0] {
                            status[0] == 200
                        } else {
                            status[1] == 200
                        }
                    })
                    .cloned()
                    .collect();
                let named: BTreeSet<_> = message.items.iter().cloned().collect();
                assert_eq!(named, expected, "step {step}: {heard:?} last {prior:?}");
            }
        }
    }

    Ok(())
}
