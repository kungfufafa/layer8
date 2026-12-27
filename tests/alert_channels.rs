use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app::actions::{announce, decide_alerts, deliver_due, send_alerts, send_overdue};
use app::graph::Graph;
use app::jobs::DeliverAlerts;
use app::models::{
    Alert, AlertKind, AlertSending, Change, ChangeAction, Client, EntityKey, NotificationChannel, Project,
    SendingState, ServiceKind, SubjectType, Subscription, User,
};
use app::support::webhook::Webhook;
use app::testing::{stored_sessions, with_stored_sessions};
use laravel::http::client;
use laravel::model::{create, update};
use laravel::queue;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

const TELEGRAM: &str = "api.telegram.org/*";
const SECRET: &str = "whsec-test-0123456789";
/// What a webhook answers with, which must not show up anywhere in Layer8.
const ANSWER: &str = "answer-token-123";

fn at(time: &str) -> Timestamp {
    time.parse().expect("the time is valid")
}

fn on(date: &str) -> Date {
    date.parse().expect("the date is valid")
}

/// What a webhook was sent.
#[derive(Clone, Debug)]
struct Heard {
    headers: BTreeMap<String, String>,
    body: String,
}

/// How the receiver answers one request.
#[derive(Clone, Copy, Debug)]
enum Answer {
    Status(u16),
    RedirectTo(u16),
    Nothing,
}

/// A small HTTP server that answers each request with the next of its answers, else with 200, and keeps what
/// it was sent.
#[derive(Clone)]
struct Receiver {
    port: u16,
    answers: Arc<Mutex<VecDeque<Answer>>>,
    heard: Arc<Mutex<Vec<Heard>>>,
}

impl Receiver {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a free port");
        let receiver = Self {
            port: listener.local_addr().expect("an address").port(),
            answers: Arc::default(),
            heard: Arc::default(),
        };
        let serving = receiver.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let answer = serving
                    .answers
                    .lock()
                    .expect("the answers")
                    .pop_front()
                    .unwrap_or(Answer::Status(200));
                tokio::spawn(serving.clone().answer(stream, answer));
            }
        });

        receiver
    }

    /// An address with a key in it, as n8n and others give them out.
    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/webhook/layer8?key=path-key-456", self.port)
    }

    fn answer_with(&self, answers: impl IntoIterator<Item = Answer>) {
        self.answers.lock().expect("the answers").extend(answers);
    }

    fn heard(&self) -> Vec<Heard> {
        self.heard.lock().expect("what was heard").clone()
    }

    async fn answer(self, stream: TcpStream, answer: Answer) {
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
        self.heard.lock().expect("what was heard").push(Heard {
            headers,
            body: String::from_utf8(body).expect("a text body"),
        });

        let reply = match answer {
            Answer::Status(status) => format!(
                "HTTP/1.1 {status} Answer\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{ANSWER}",
                ANSWER.len()
            ),
            Answer::RedirectTo(port) => format!(
                "HTTP/1.1 302 Found\r\nlocation: http://127.0.0.1:{port}/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
            ),
            Answer::Nothing => {
                tokio::time::sleep(Duration::from_secs(30)).await;
                return;
            }
        };
        writer.write_all(reply.as_bytes()).await.expect("the answer is written");
    }
}

/// HMAC-SHA256 as RFC 2104 writes it down, so that the signature is checked by other code than made it.
fn hmac_sha256(key: &[u8], message: &[u8]) -> String {
    let mut block = [0_u8; 64];
    if key.len() > block.len() {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(block.map(|byte| byte ^ 0x36));
    inner.update(message);
    let mut outer = Sha256::new();
    outer.update(block.map(|byte| byte ^ 0x5c));
    outer.update(inner.finalize());

    outer.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn admin() -> laravel::Result<User> {
    User::factory().create().await
}

async fn add_webhook(
    app: &Application,
    admin: &User,
    url: &str,
    secret: Option<&str>,
) -> laravel::Result<NotificationChannel> {
    app.post("/notification-channels")
        .json(json!({ "name": "n8n", "kind": "webhook", "timezone": "Asia/Jakarta", "url": url, "secret": secret }))
        .acting_as(admin)
        .await
        .assert_valid(&[]);

    NotificationChannel::query()
        .filter(NotificationChannel::name.eq("n8n"))
        .first_or_fail()
        .await
}

async fn add_telegram(app: &Application, admin: &User) -> laravel::Result<()> {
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

    Ok(())
}

async fn subscription(name: &str, expires_on: &str) -> laravel::Result<Subscription> {
    create!(Subscription {
        service_kind: ServiceKind::Domain,
        plan_name: name,
        expires_on: on(expires_on),
    })
    .await
}

async fn channel(id: u64) -> laravel::Result<NotificationChannel> {
    NotificationChannel::find_or_fail(id).await
}

async fn sendings() -> laravel::Result<Vec<AlertSending>> {
    AlertSending::query().order_by(AlertSending::id).get().await
}

#[laravel::test]
async fn the_signature_is_checked_with_the_example_of_rfc_4231() {
    assert_eq!(
        hmac_sha256(b"Jefe", b"what do ya want for nothing?"),
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
}

#[laravel::test]
async fn a_webhook_gets_a_documented_body_that_its_secret_signs(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let receiver = Receiver::start().await;
    let webhook = add_webhook(&app, &admin, &receiver.url(), Some(SECRET)).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let client = create!(Client { name: "Klien Alfa" }).await?;
    let project = create!(Project {
        client: &client,
        name: "Alfa Web"
    })
    .await?;
    let domain = subscription("alfa.example", "2027-01-10").await?;
    app.post("/project-assignments")
        .acting_as(&admin)
        .json(json!({ "project_id": project.id, "entities": [EntityKey::from(&domain)] }))
        .await
        .assert_redirect();

    send_alerts().await?;

    let [heard] = receiver.heard().try_into().expect("one request");
    let sending = sendings().await?.remove(0);
    assert_eq!(heard.headers["content-type"], "application/json");
    assert_eq!(heard.headers["user-agent"], "Layer8");
    assert_eq!(heard.headers["x-layer8-event"], "problem");
    assert_eq!(heard.headers["x-layer8-delivery"], sending.id.to_string());
    let timestamp = &heard.headers["x-layer8-timestamp"];
    assert_eq!(timestamp, &at("2026-12-24T03:00:00Z").as_second().to_string());
    let signed = format!("{timestamp}.{}", heard.body);
    assert_eq!(
        heard.headers["x-layer8-signature"],
        format!("sha256={}", hmac_sha256(SECRET.as_bytes(), signed.as_bytes()))
    );

    let body: serde_json::Value = serde_json::from_str(&heard.body)?;
    let link = laravel::url::to("/renewals").to_string();
    assert_eq!(
        body,
        json!({
            "version": 1,
            "id": sending.id.to_string(),
            "event": "problem",
            "title": "alfa.example",
            "reason": "Langganannya habis 10/01/2027, 17 hari lagi.",
            "text": format!("alfa.example\n\nLangganannya habis 10/01/2027, 17 hari lagi.\n\n{link}"),
            "items": [{
                "subject": format!("subscription:{}", domain.id),
                "name": "alfa.example",
                "detail": "Langganannya habis 10/01/2027, 17 hari lagi.",
                "clients": ["Klien Alfa"],
            }],
            "place": null,
            "since": null,
            "until": null,
            "link": link,
        })
    );
    assert_eq!(sendings().await?[0].state, SendingState::Sent);
    assert!(channel(webhook.id).await?.sent_at.is_some());

    Ok(())
}

#[laravel::test]
async fn a_webhook_without_a_secret_is_not_signed(app: Application) -> laravel::Result<()> {
    let receiver = Receiver::start().await;
    add_webhook(&app, &admin().await?, &receiver.url(), None).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    subscription("alfa.example", "2027-01-10").await?;

    send_alerts().await?;

    let [heard] = receiver.heard().try_into().expect("one request");
    assert!(!heard.headers.contains_key("x-layer8-signature"));

    Ok(())
}

#[laravel::test]
async fn a_failing_webhook_holds_up_no_other_channel_and_is_tried_again(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let receiver = Receiver::start().await;
    add_telegram(&app, &admin).await?;
    let webhook = add_webhook(&app, &admin, &receiver.url(), Some(SECRET)).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    subscription("alfa.example", "2027-01-10").await?;
    receiver.answer_with([Answer::Status(500)]);
    let http = client::fake()
        .with(TELEGRAM, json!({ "ok": true, "result": {} }))
        .allow_stray_requests([format!("http://127.0.0.1:{}/*", receiver.port)]);

    send_alerts().await?;
    let failing = channel(webhook.id).await?;
    assert_eq!(
        failing.failure.as_deref(),
        Some("Alamatnya menjawab dengan status 500.")
    );
    assert_eq!(failing.failed_at, Some(at("2026-12-24T03:00:00Z")));
    let page = app.get("/monitors").acting_as(&admin).await;
    page.assert_ok();
    for hidden in [ANSWER, "path-key-456", SECRET] {
        assert!(!page.text().contains(hidden), "{hidden} reached the page");
    }
    page.assert_inertia()
        .equals("channels.1.chat_name", format!("http://127.0.0.1:{}", receiver.port))
        .equals("channels.1.failure", "Alamatnya menjawab dengan status 500.");

    // Nothing is due before its minute is up...
    send_alerts().await?;
    assert_eq!(receiver.heard().len(), 1);

    app.travel(1.minutes());
    send_alerts().await?;
    app.travel(1.hours());
    send_alerts().await?;

    let heard = receiver.heard();
    assert_eq!(heard.len(), 2);
    assert_eq!(heard[0].body, heard[1].body);
    assert_eq!(
        heard[0].headers["x-layer8-delivery"],
        heard[1].headers["x-layer8-delivery"]
    );
    assert_eq!(
        http.sent()
            .iter()
            .filter(|request| request.url().ends_with("/sendMessage"))
            .count(),
        1
    );
    let working = channel(webhook.id).await?;
    assert_eq!((working.failure, working.failed_at), (None, None));
    assert_eq!(
        sendings()
            .await?
            .iter()
            .map(|sending| (sending.state, sending.attempts))
            .collect::<Vec<_>>(),
        [(SendingState::Sent, 1), (SendingState::Sent, 2)]
    );

    Ok(())
}

#[laravel::test]
async fn a_webhook_that_keeps_failing_is_tried_every_hour_while_the_problem_lasts(
    app: Application,
) -> laravel::Result<()> {
    let admin = admin().await?;
    let receiver = Receiver::start().await;
    let webhook = add_webhook(&app, &admin, &receiver.url(), None).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let mut domain = subscription("alfa.example", "2027-01-10").await?;
    receiver.answer_with([Answer::Status(503); 10]);

    for minutes in [0, 1, 5, 15, 60, 59, 1] {
        app.travel(minutes.minutes());
        send_alerts().await?;
    }

    assert_eq!(receiver.heard().len(), 6);
    let [sending] = sendings().await?.try_into().expect("one sending");
    assert_eq!((sending.state, sending.attempts), (SendingState::Queued, 6));
    assert_eq!(sending.next_try_at, at("2026-12-24T06:21:00Z"));
    assert_eq!(
        sending.failure.as_deref(),
        Some("Alamatnya menjawab dengan status 503.")
    );
    let failing = channel(webhook.id).await?;
    assert_eq!(failing.failing_since, Some(at("2026-12-24T03:00:00Z")));
    assert_eq!(failing.failed_at, Some(at("2026-12-24T05:21:00Z")));
    app.get("/monitors")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("channels.0.failing_since", "2026-12-24T03:00:00Z")
        .equals("channels.0.retry_at", "2026-12-24T06:21:00Z");

    update!(domain {
        expires_on: on("2028-06-01")
    })
    .await?;
    app.travel(1.days());
    send_alerts().await?;

    assert_eq!(receiver.heard().len(), 6);
    assert_eq!(sendings().await?[0].state, SendingState::Dropped);
    app.get("/monitors")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("channels.0.is_waiting", false);

    Ok(())
}

#[laravel::test]
async fn what_says_nothing_that_lasts_is_given_up_after_four_tries(app: Application) -> laravel::Result<()> {
    let receiver = Receiver::start().await;
    add_webhook(&app, &admin().await?, &receiver.url(), None).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    receiver.answer_with([Answer::Status(503); 10]);
    let channels = NotificationChannel::query().get().await?;
    announce(
        &channels,
        &Graph::load().await?,
        Alert::example(AlertKind::Problem),
        &[],
        async || Ok(()),
    )
    .await?;

    for minutes in [0, 1, 5, 15, 60, 60] {
        app.travel(minutes.minutes());
        send_alerts().await?;
    }

    assert_eq!(receiver.heard().len(), 4);
    let [sending] = sendings().await?.try_into().expect("one sending");
    assert_eq!((sending.state, sending.attempts), (SendingState::Failed, 4));

    Ok(())
}

#[laravel::test]
async fn a_slow_webhook_is_given_up_on_after_ten_seconds(app: Application) -> laravel::Result<()> {
    let receiver = Receiver::start().await;
    let webhook = add_webhook(&app, &admin().await?, &receiver.url(), None).await?;
    subscription("alfa.example", "2027-01-10").await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    receiver.answer_with([Answer::Nothing]);

    let started = std::time::Instant::now();
    send_alerts().await?;

    assert!(started.elapsed() < Duration::from_secs(25));
    assert_eq!(
        channel(webhook.id).await?.failure.as_deref(),
        Some("Alamatnya tidak menjawab dalam 10 detik.")
    );

    Ok(())
}

#[laravel::test]
async fn a_webhook_that_is_not_there_can_not_be_reached(app: Application) -> laravel::Result<()> {
    let port = TcpListener::bind("127.0.0.1:0").await?.local_addr()?.port();
    let webhook = add_webhook(&app, &admin().await?, &format!("http://127.0.0.1:{port}/"), None).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    subscription("alfa.example", "2027-01-10").await?;

    send_alerts().await?;

    assert_eq!(
        channel(webhook.id).await?.failure.as_deref(),
        Some("Alamatnya tidak bisa dihubungi.")
    );

    Ok(())
}

#[laravel::test]
async fn a_redirect_is_not_followed(app: Application) -> laravel::Result<()> {
    let receiver = Receiver::start().await;
    let elsewhere = Receiver::start().await;
    let webhook = add_webhook(&app, &admin().await?, &receiver.url(), None).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    subscription("alfa.example", "2027-01-10").await?;
    receiver.answer_with([Answer::RedirectTo(elsewhere.port)]);

    send_alerts().await?;

    assert!(elsewhere.heard().is_empty());
    assert_eq!(
        channel(webhook.id).await?.failure.as_deref(),
        Some("Alamatnya mengalihkan ke tempat lain (status 302), dan Layer8 tidak mengikutinya. Isi alamat tujuannya.")
    );

    Ok(())
}

#[laravel::test]
async fn only_http_addresses_are_taken(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    for url in [
        "ftp://192.0.2.1/",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "http://",
    ] {
        app.post("/notification-channels")
            .json(json!({ "name": "n8n", "kind": "webhook", "timezone": "Asia/Jakarta", "url": url }))
            .acting_as(&admin)
            .await
            .assert_invalid(&["url"]);
    }
    assert_eq!(NotificationChannel::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn an_address_and_secret_are_kept_until_they_are_replaced(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let receiver = Receiver::start().await;
    let webhook = add_webhook(&app, &admin, &receiver.url(), Some(SECRET)).await?;
    let change = async |changes: serde_json::Value| -> laravel::Result<Webhook> {
        let mut input = json!({ "name": "n8n", "timezone": "Asia/Jakarta" });
        input
            .as_object_mut()
            .expect("an object")
            .extend(changes.as_object().expect("an object").clone());
        app.put(format!("/notification-channels/{}", webhook.id))
            .json(input)
            .acting_as(&admin)
            .await
            .assert_valid(&[]);
        let channel = channel(webhook.id).await?;
        channel.read_settings::<Webhook>()
    };

    let kept = change(json!({})).await?;
    assert_eq!(
        (kept.url.as_str(), kept.secret.as_deref()),
        (receiver.url().as_str(), Some(SECRET))
    );

    let removed = change(json!({ "remove_secret": true })).await?;
    assert_eq!(removed.secret, None);

    let moved = change(json!({ "url": "https://n8n.example.com/webhook/x", "secret": "new-secret" })).await?;
    assert_eq!(
        (moved.url.as_str(), moved.secret.as_deref()),
        ("https://n8n.example.com/webhook/x", Some("new-secret"))
    );
    assert_eq!(channel(webhook.id).await?.chat_name, "https://n8n.example.com");

    Ok(())
}

#[laravel::test]
async fn two_processes_never_send_the_same_alert(app: Application) -> laravel::Result<()> {
    let receiver = Receiver::start().await;
    let webhook = add_webhook(&app, &admin().await?, &receiver.url(), None).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    subscription("alfa.example", "2027-01-10").await?;
    subscription("beta.example", "2026-12-30").await?;
    let queue = queue::fake();
    send_alerts().await?;
    queue.assert_pushed_times::<DeliverAlerts>(1);

    let webhook = channel(webhook.id).await?;
    let (first, second) = tokio::join!(deliver_due(&webhook), deliver_due(&webhook));
    first?;
    second?;

    assert_eq!(receiver.heard().len(), 1);
    assert_eq!(sendings().await?[0].state, SendingState::Sent);

    Ok(())
}

#[laravel::test]
async fn the_scheduler_sends_what_the_queue_did_not_take_in_time(app: Application) -> laravel::Result<()> {
    let receiver = Receiver::start().await;
    add_webhook(&app, &admin().await?, &receiver.url(), None).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    subscription("alfa.example", "2027-01-10").await?;
    let queue = queue::fake();

    send_alerts().await?;
    app.travel(1.minutes());
    send_alerts().await?;
    assert!(receiver.heard().is_empty());
    queue.assert_pushed_times::<DeliverAlerts>(1);

    app.travel(2.minutes());
    send_alerts().await?;
    assert_eq!(receiver.heard().len(), 1);

    // The job that the worker takes at last finds nothing left...
    deliver_due(&NotificationChannel::query().first_or_fail().await?).await?;
    assert_eq!(receiver.heard().len(), 1);

    Ok(())
}

/// Deciding never waits for a channel, so that the checks of the next minute don't either. What the queue
/// didn't take is sent by a task of its own.
#[laravel::test]
async fn deciding_never_waits_for_a_channel(app: Application) -> laravel::Result<()> {
    let receiver = Receiver::start().await;
    add_webhook(&app, &admin().await?, &receiver.url(), None).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let _queue = queue::fake();
    subscription("alfa.example", "2027-01-10").await?;
    decide_alerts().await?;
    app.travel(3.minutes());
    subscription("beta.example", "2027-01-11").await?;

    decide_alerts().await?;
    assert!(receiver.heard().is_empty());
    send_overdue().await?;

    assert_eq!(receiver.heard().len(), 2);

    Ok(())
}

#[laravel::test]
async fn what_a_dead_process_was_sending_is_sent_again(app: Application) -> laravel::Result<()> {
    let receiver = Receiver::start().await;
    add_webhook(&app, &admin().await?, &receiver.url(), None).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    subscription("alfa.example", "2027-01-10").await?;
    subscription("beta.example", "2027-03-01").await?;
    let _queue = queue::fake();
    send_alerts().await?;
    let die_while_sending = async |attempts: i32| {
        let mut sending = AlertSending::query().latest(AlertSending::id).first_or_fail().await?;
        update!(sending {
            state: SendingState::Sending,
            claim: "dead",
            claimed_at: laravel::now().timestamp(),
            attempts: attempts,
        })
        .await
    };
    die_while_sending(1).await?;

    app.travel(9.minutes());
    send_alerts().await?;
    assert!(receiver.heard().is_empty());

    app.travel(2.minutes());
    send_alerts().await?;
    assert_eq!(receiver.heard().len(), 1);
    let [sending] = sendings().await?.try_into().expect("one sending");
    assert_eq!((sending.state, sending.attempts), (SendingState::Sent, 2));

    // What lasts is sent again after any number of tries...
    let mut beta = Subscription::query()
        .filter(Subscription::plan_name.eq("beta.example"))
        .first_or_fail()
        .await?;
    update!(beta {
        expires_on: on("2026-12-30")
    })
    .await?;
    send_alerts().await?;
    die_while_sending(7).await?;
    app.travel(11.minutes());
    send_alerts().await?;

    assert_eq!(receiver.heard().len(), 2);
    let last = sendings().await?.remove(1);
    assert_eq!((last.state, last.attempts), (SendingState::Sent, 8));

    Ok(())
}

#[laravel::test]
async fn what_happened_once_and_died_on_its_last_try_is_told_as_failed(app: Application) -> laravel::Result<()> {
    let receiver = Receiver::start().await;
    add_webhook(&app, &admin().await?, &receiver.url(), None).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let _queue = queue::fake();
    let channels = NotificationChannel::query().get().await?;
    announce(
        &channels,
        &Graph::load().await?,
        Alert::example(AlertKind::Problem),
        &[],
        async || Ok(()),
    )
    .await?;
    let mut sending = AlertSending::query().first_or_fail().await?;
    update!(sending {
        state: SendingState::Sending,
        claim: "dead",
        claimed_at: laravel::now().timestamp(),
        attempts: 4,
    })
    .await?;

    app.travel(11.minutes());
    send_alerts().await?;

    assert!(receiver.heard().is_empty());
    let [sending] = sendings().await?.try_into().expect("one sending");
    assert_eq!(sending.state, SendingState::Failed);
    assert_eq!(
        sending.failure.as_deref(),
        Some("Layer8 berhenti saat mengirim ini, jadi mungkin tidak sampai.")
    );

    Ok(())
}

/// Nothing goes out to a paused channel. Once it's resumed, it hears at once what is still true, what waited
/// before and what began meanwhile, and never what was solved meanwhile.
#[laravel::test]
async fn a_resumed_channel_hears_at_once_what_is_still_true(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let receiver = Receiver::start().await;
    let webhook = add_webhook(&app, &admin, &receiver.url(), None).await?;
    let path = format!("/notification-channels/{}/pause", webhook.id);
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let mut alfa = subscription("alfa.example", "2027-01-10").await?;
    receiver.answer_with([Answer::Status(500)]);
    send_alerts().await?;

    app.post(&path).acting_as(&admin).await.assert_redirect();
    for (minute, name) in [(1, "beta.example"), (2, "gamma.example")] {
        app.travel_to(at(&format!("2026-12-24T03:0{minute}:00Z")));
        subscription(name, "2027-01-11").await?;
        send_alerts().await?;
    }
    let mut gamma = Subscription::query()
        .filter(Subscription::plan_name.eq("gamma.example"))
        .first_or_fail()
        .await?;
    update!(gamma {
        expires_on: on("2028-06-01")
    })
    .await?;
    update!(alfa {
        expires_on: on("2028-06-01")
    })
    .await?;
    app.travel(1.days());
    send_alerts().await?;
    assert_eq!(receiver.heard().len(), 1);
    app.get("/monitors")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("channels.0.is_waiting", true);

    app.delete(&path).acting_as(&admin).await.assert_redirect();
    assert_eq!(
        receiver.heard().len(),
        2,
        "what waited goes with the answer to resuming"
    );
    app.travel(1.hours());
    send_alerts().await?;

    let heard = receiver.heard();
    assert_eq!(heard.len(), 2);
    assert!(heard[1].body.contains("beta.example"), "{}", heard[1].body);
    assert_eq!(
        sendings()
            .await?
            .iter()
            .map(|sending| sending.state)
            .collect::<Vec<_>>(),
        [SendingState::Dropped, SendingState::Sent, SendingState::Dropped]
    );
    app.get("/monitors")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("channels.0.is_waiting", false)
        .equals("channels.0.failure", serde_json::Value::Null);

    Ok(())
}

/// What comes after a sending that failed waits behind it, so that a channel that is down costs one time limit.
#[laravel::test]
async fn what_comes_after_a_sending_that_failed_waits_behind_it(app: Application) -> laravel::Result<()> {
    let receiver = Receiver::start().await;
    let webhook = add_webhook(&app, &admin().await?, &receiver.url(), None).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let (channels, graph) = (NotificationChannel::query().get().await?, Graph::load().await?);
    for kind in [AlertKind::Problem, AlertKind::Down, AlertKind::Certificate] {
        announce(&channels, &graph, Alert::example(kind), &[], async || Ok(())).await?;
    }
    receiver.answer_with([Answer::Status(503); 3]);

    deliver_due(&channel(webhook.id).await?).await?;

    assert_eq!(receiver.heard().len(), 1);
    let left: Vec<_> = sendings()
        .await?
        .iter()
        .map(|sending| (sending.state, sending.attempts, sending.claim.is_some()))
        .collect();
    assert_eq!(
        left,
        [
            (SendingState::Queued, 1, false),
            (SendingState::Queued, 0, false),
            (SendingState::Queued, 0, false),
        ]
    );

    Ok(())
}

/// A channel that comes back hears what waited for it at once and in its order, whether a sending or "Kirim tes"
/// arrived first. While it fails, it's tried with its oldest sending alone when that one's turn comes, so that it
/// costs one time limit, and what is new for it doesn't make it be tried sooner.
#[laravel::test]
async fn a_channel_that_works_again_hears_what_waited_at_once_and_in_its_order(
    app: Application,
) -> laravel::Result<()> {
    let admin = admin().await?;
    let receiver = Receiver::start().await;
    let webhook = add_webhook(&app, &admin, &receiver.url(), None).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    receiver.answer_with([Answer::Status(503); 5]);
    for (minutes, name) in [
        (0, "alfa.example"),
        (1, "beta.example"),
        (5, "gamma.example"),
        (15, "delta.example"),
    ] {
        app.travel(minutes.minutes());
        subscription(name, "2027-01-10").await?;
        send_alerts().await?;
    }
    assert_eq!(receiver.heard().len(), 4);
    assert!(receiver.heard().iter().all(|heard| heard.body.contains("alfa.example")));

    app.travel(1.minutes());
    subscription("epsilon.example", "2027-01-10").await?;
    send_alerts().await?;
    assert_eq!(receiver.heard().len(), 4);
    app.post("/channel-tests")
        .json(json!({ "notification_channel_id": webhook.id }))
        .acting_as(&admin)
        .await
        .assert_invalid(&["test"]);
    app.post("/channel-tests")
        .json(json!({ "notification_channel_id": webhook.id }))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);

    let order: Vec<String> = receiver.heard()[5..]
        .iter()
        .map(|heard| heard.headers["x-layer8-delivery"].clone())
        .collect();
    let sent: Vec<String> = sendings().await?.iter().map(|sending| sending.id.to_string()).collect();
    assert_eq!(order, ["test".to_owned()].into_iter().chain(sent).collect::<Vec<_>>());
    assert!(
        sendings()
            .await?
            .iter()
            .all(|sending| sending.state == SendingState::Sent && sending.sent_at == Some(laravel::now().timestamp()))
    );

    Ok(())
}
#[laravel::test(app = with_stored_sessions)]
async fn a_refused_webhook_leaves_its_secret_and_address_in_no_session(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let receiver = Receiver::start().await;
    let url = receiver.url();
    let name = "n".repeat(101);

    // A form that isn't sent as JSON is what keeps its fields for the next page...
    app.post("/notification-channels")
        .form([
            ("name", name.as_str()),
            ("kind", "webhook"),
            ("timezone", "Asia/Jakarta"),
            ("url", url.as_str()),
            ("secret", SECRET),
        ])
        .acting_as(&admin)
        .await
        .assert_invalid(&["name"]);
    app.post("/channel-tests")
        .form([
            ("kind", "webhook"),
            ("timezone", "Nowhere/Else"),
            ("url", url.as_str()),
            ("secret", SECRET),
        ])
        .acting_as(&admin)
        .await
        .assert_invalid(&["timezone"]);

    let sessions = stored_sessions().await?;
    assert!(
        sessions.iter().any(|payload| payload.contains("_old_input")),
        "no input was kept: {sessions:?}"
    );
    for payload in sessions {
        for hidden in [SECRET, "path-key-456"] {
            assert!(!payload.contains(hidden), "{hidden} rests in a session: {payload}");
        }
    }

    Ok(())
}

#[laravel::test]
async fn every_change_to_a_channel_is_in_the_history_with_its_author(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let receiver = Receiver::start().await;
    let webhook = add_webhook(&app, &admin, &receiver.url(), Some(SECRET)).await?;
    let path = format!("/notification-channels/{}", webhook.id);
    app.put(&path)
        .json(json!({ "name": "n8n", "timezone": "UTC", "secret": "whsec-new-0123456789" }))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    app.post(format!("{path}/pause"))
        .acting_as(&admin)
        .await
        .assert_redirect();
    app.delete(format!("{path}/pause"))
        .acting_as(&admin)
        .await
        .assert_redirect();
    app.delete(&path).acting_as(&admin).await.assert_redirect();

    let changes = Change::query()
        .filter(Change::subject_type.eq(SubjectType::Channel) & Change::subject_id.eq(webhook.id))
        .order_by(Change::id)
        .get()
        .await?;
    let told: Vec<(ChangeAction, &str, &str)> = changes
        .iter()
        .map(|change| (change.action, change.summary.as_str(), change.changed_by.as_str()))
        .collect();
    let by = admin.name.as_str();
    assert_eq!(
        told,
        [
            (ChangeAction::Create, "Saluran peringatan n8n ditambahkan.", by),
            (ChangeAction::Update, "Saluran peringatan n8n diubah.", by),
            (ChangeAction::Update, "Saluran peringatan n8n dijeda.", by),
            (ChangeAction::Update, "Saluran peringatan n8n aktif lagi.", by),
            (ChangeAction::Delete, "Saluran peringatan n8n dihapus.", by),
        ]
    );
    let history = app.get("/changes").acting_as(&admin).await;
    history.assert_ok();
    for hidden in [SECRET, "whsec-new-0123456789", "path-key-456"] {
        assert!(!history.text().contains(hidden), "{hidden} reached the history");
    }

    Ok(())
}

/// Settings that were written with another APP_KEY are entered again, and then saved.
#[laravel::test]
async fn channels_that_this_key_can_not_read_take_new_settings(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let receiver = Receiver::start().await;
    let mut webhook = add_webhook(&app, &admin, &receiver.url(), Some(SECRET)).await?;
    update!(webhook {
        settings: "written-with-a-key-that-is-gone"
    })
    .await?;
    let path = format!("/notification-channels/{}", webhook.id);
    let url = receiver.url();

    for (body, refused) in [
        (json!({ "name": "n8n", "timezone": "UTC" }), Some("url")),
        (json!({ "name": "n8n", "timezone": "UTC", "url": url }), Some("secret")),
        (
            json!({ "name": "n8n", "timezone": "UTC", "url": url, "secret": "whsec-new-0123456789" }),
            None,
        ),
    ] {
        let response = app.put(&path).json(body).acting_as(&admin).await;
        match refused {
            Some(field) => response.assert_invalid(&[field]),
            None => response.assert_valid(&[]),
        };
    }
    let saved: Webhook = channel(webhook.id).await?.read_settings()?;
    assert_eq!(saved.secret.as_deref(), Some("whsec-new-0123456789"));

    add_telegram(&app, &admin).await?;
    let mut telegram = NotificationChannel::query()
        .filter(NotificationChannel::name.eq("Grup infra"))
        .first_or_fail()
        .await?;
    update!(telegram {
        token: "written-with-a-key-that-is-gone"
    })
    .await?;
    let _http = client::fake().with(
        TELEGRAM,
        json!({ "ok": true, "result": { "id": -100200, "title": "Infra", "type": "supergroup" } }),
    );
    let fields = json!({ "name": "Grup infra", "chat_id": "-100200", "is_silent": false, "timezone": "Asia/Jakarta",
        "down_message": "MATI {nama}", "up_message": "NYALA {nama}", "certificate_message": "SSL {nama}",
        "problem_message": "MASALAH {nama}" });
    let path = format!("/notification-channels/{}", telegram.id);
    app.put(&path)
        .json(fields.clone())
        .acting_as(&admin)
        .await
        .assert_invalid(&["token"]);
    let mut with_token = fields;
    with_token["token"] = json!("123456:another-secret");
    app.put(&path)
        .json(with_token)
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    assert_eq!(channel(telegram.id).await?.chat()?.token, "123456:another-secret");

    Ok(())
}

#[laravel::test]
async fn a_removed_channel_takes_what_waits_for_it_along(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let receiver = Receiver::start().await;
    let webhook = add_webhook(&app, &admin, &receiver.url(), None).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    subscription("alfa.example", "2027-01-10").await?;
    receiver.answer_with([Answer::Status(500)]);
    send_alerts().await?;

    app.delete(format!("/notification-channels/{}", webhook.id))
        .acting_as(&admin)
        .await
        .assert_redirect();

    assert!(sendings().await?.is_empty());

    Ok(())
}

#[laravel::test]
async fn a_webhook_can_be_tried_before_and_after_it_is_saved(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;
    let receiver = Receiver::start().await;
    app.post("/channel-tests")
        .json(json!({ "kind": "webhook", "url": receiver.url(), "secret": SECRET, "timezone": "Asia/Jakarta" }))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    let [heard] = receiver.heard().try_into().expect("one request");
    assert_eq!(heard.headers["x-layer8-event"], "test");
    assert_eq!(heard.headers["x-layer8-delivery"], "test");
    let body: serde_json::Value = serde_json::from_str(&heard.body)?;
    assert_eq!(
        (&body["id"], &body["title"], &body["reason"], &body["items"]),
        (
            &json!("test"),
            &json!("Tes dari Layer8"),
            &json!("Ini cuma tes."),
            &json!([])
        )
    );
    let signed = format!("{}.{}", heard.headers["x-layer8-timestamp"], heard.body);
    assert_eq!(
        heard.headers["x-layer8-signature"],
        format!("sha256={}", hmac_sha256(SECRET.as_bytes(), signed.as_bytes()))
    );

    let webhook = add_webhook(&app, &admin, &receiver.url(), None).await?;
    receiver.answer_with([Answer::Status(404)]);
    app.post("/channel-tests")
        .json(json!({ "notification_channel_id": webhook.id }))
        .acting_as(&admin)
        .await
        .assert_invalid(&["test"]);

    app.post("/channel-tests")
        .json(json!({ "notification_channel_id": webhook.id }))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    assert_eq!(receiver.heard().len(), 3);
    assert!(channel(webhook.id).await?.sent_at.is_some());

    Ok(())
}

#[laravel::test]
async fn only_admins_reach_channels(app: Application) -> laravel::Result<()> {
    let receiver = Receiver::start().await;
    let webhook = add_webhook(&app, &admin().await?, &receiver.url(), None).await?;
    let path = format!("/notification-channels/{}", webhook.id);

    for person in [
        User::factory().viewer().create().await?,
        User::factory().editor().limited().create().await?,
        User::factory().editor().create().await?,
    ] {
        app.post("/notification-channels")
            .json(json!({ "name": "n8n", "kind": "webhook", "timezone": "Asia/Jakarta", "url": receiver.url() }))
            .acting_as(&person)
            .await
            .assert_forbidden();
        for body in [
            json!({ "notification_channel_id": webhook.id }),
            json!({ "kind": "webhook", "url": receiver.url(), "timezone": "Asia/Jakarta" }),
        ] {
            app.post("/channel-tests")
                .json(body)
                .acting_as(&person)
                .await
                .assert_forbidden();
        }
        app.put(&path)
            .json(json!({ "name": "n8n", "timezone": "UTC", "url": "http://127.0.0.1:9/" }))
            .acting_as(&person)
            .await
            .assert_forbidden();
        app.post(format!("{path}/pause"))
            .acting_as(&person)
            .await
            .assert_forbidden();
        app.delete(&path).acting_as(&person).await.assert_forbidden();
    }

    assert!(receiver.heard().is_empty());
    assert!(!channel(webhook.id).await?.is_paused);

    Ok(())
}
