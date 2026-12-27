use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app::actions::send_alerts;
use app::config::services::Smtp;
use app::models::{
    AlertSending, LinkedAccount, Mailbox, NotificationChannel, SendingState, ServiceKind, Source, Subscription,
    SyncFailure, User,
};
use laravel::model::{create, update};
use laravel::queue;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

fn at(time: &str) -> Timestamp {
    time.parse().expect("the time is valid")
}

fn on(date: &str) -> Date {
    date.parse().expect("the date is valid")
}

/// The mail servers of the apps that tests made, by their port, so that tests running side by side never take each
/// other's.
static SMTP_SERVERS: Mutex<BTreeMap<u16, std::net::TcpListener>> = Mutex::new(BTreeMap::new());

fn app_with_smtp() -> Application {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().expect("an address").port();
    SMTP_SERVERS.lock().expect("the servers").insert(port, listener);
    let port = port.to_string();

    app::testing::configure()
        .with_envs([
            ("MAIL_MAILER", "smtp"),
            ("MAIL_HOST", "127.0.0.1"),
            ("MAIL_PORT", port.as_str()),
            ("MAIL_ENCRYPTION", "none"),
            ("MAIL_FROM_ADDRESS", "layer8@example.com"),
        ])
        .create()
}

fn app_with_unreachable_mail() -> Application {
    app::testing::configure()
        .with_envs([("MAIL_MAILER", "smtp"), ("MAIL_HOST", "127.0.0.1"), ("MAIL_PORT", "1")])
        .create()
}

/// How the mail server answers one connection.
#[derive(Clone, Copy, Debug)]
enum Mood {
    Takes,
    RefusesRecipients,
    Silent,
}

/// The mail server of this test's app, which answers each connection in the next of its moods, and keeps every
/// line of each.
fn serve_smtp(app: &Application, moods: Vec<Mood>) -> Arc<Mutex<Vec<Vec<String>>>> {
    let port = app.config().section::<Smtp>().port;
    let listener = SMTP_SERVERS
        .lock()
        .expect("the servers")
        .remove(&port)
        .expect("the app's listener");
    listener.set_nonblocking(true).expect("a listener that doesn't block");
    let listener = tokio::net::TcpListener::from_std(listener).expect("a listener");
    let heard = Arc::new(Mutex::new(Vec::new()));
    let keeping = heard.clone();
    tokio::spawn(async move {
        for mood in moods {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let lines = converse(stream, mood).await;
            keeping.lock().expect("what was heard").push(lines);
        }
    });

    heard
}

async fn converse(stream: TcpStream, mood: Mood) -> Vec<String> {
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    let mut heard = Vec::new();
    let mut in_data = false;

    if let Mood::Silent = mood {
        tokio::time::sleep(Duration::from_secs(40)).await;
        return heard;
    }

    writer
        .write_all(b"220 mail.example.com ESMTP\r\n")
        .await
        .expect("a greeting");
    while let Ok(Some(line)) = lines.next_line().await {
        heard.push(line.clone());
        let reply: &[u8] = match line.as_str() {
            "." if in_data => {
                in_data = false;
                b"250 queued\r\n"
            }
            _ if in_data => continue,
            "DATA" => {
                in_data = true;
                b"354 go on\r\n"
            }
            "QUIT" => {
                writer.write_all(b"221 bye\r\n").await.ok();
                break;
            }
            _ if line.starts_with("EHLO") => b"250-mail.example.com\r\n250 8BITMIME\r\n",
            _ if line.starts_with("RCPT") && matches!(mood, Mood::RefusesRecipients) => {
                b"550 5.1.1 mailbox-token-789 unknown\r\n"
            }
            _ => b"250 ok\r\n",
        };
        writer.write_all(reply).await.expect("a reply");
    }

    heard
}

/// The headers of a message as the server got it, one per line.
fn headers(lines: &[String]) -> Vec<String> {
    let start = lines.iter().position(|line| line == "DATA").expect("a message") + 1;

    lines[start..]
        .iter()
        .take_while(|line| !line.is_empty())
        .cloned()
        .collect()
}

async fn add_email(app: &Application, admin: &User) -> laravel::Result<NotificationChannel> {
    app.post("/notification-channels")
        .json(json!({ "name": "Tim ops", "kind": "email", "timezone": "Asia/Jakarta",
            "addresses": [" Ops@Example.com ", "oncall@example.com"] }))
        .acting_as(admin)
        .await
        .assert_valid(&[]);

    NotificationChannel::query().first_or_fail().await
}

async fn subscription(name: &str, expires_on: &str) -> laravel::Result<Subscription> {
    create!(Subscription {
        service_kind: ServiceKind::Domain,
        plan_name: name,
        expires_on: on(expires_on),
    })
    .await
}

#[laravel::test(app = app_with_smtp)]
async fn problems_are_emailed_once_each_and_several_at_once_in_one_message(app: Application) -> laravel::Result<()> {
    let heard = serve_smtp(
        &app,
        vec![
            Mood::Takes,
            Mood::Takes,
            Mood::Takes,
            Mood::RefusesRecipients,
            Mood::Silent,
        ],
    );
    let admin = User::factory().create().await?;
    let channel = add_email(&app, &admin).await?;
    assert_eq!(channel.chat_name, "ops@example.com, oncall@example.com");
    assert_eq!(
        channel.read_settings::<Mailbox>()?.addresses,
        ["ops@example.com", "oncall@example.com"]
    );
    app.travel_to(at("2026-12-24T03:00:00Z"));

    app.post("/channel-tests")
        .json(json!({ "notification_channel_id": channel.id }))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);

    // A name can't add a header of its own...
    subscription("alfa.example\r\nBcc: evil@example.com", "2027-01-10").await?;
    send_alerts().await?;

    subscription("beta.example", "2027-01-11").await?;
    create!(LinkedAccount::factory() {
        source: Source::Cloudflare,
        name: "Cloudflare utama",
        failure: SyncFailure::Unauthorized,
    })
    .await?;
    send_alerts().await?;

    subscription("gamma.example", "2027-01-12").await?;
    send_alerts().await?;
    let refused = NotificationChannel::find_or_fail(channel.id).await?;
    assert_eq!(
        refused.failure.as_deref(),
        Some("Server email menolak emailnya di RCPT (kode 550). Periksa alamat dan pengaturan MAIL_.")
    );

    app.travel(1.hours());
    subscription("delta.example", "2027-01-13").await?;
    let started = std::time::Instant::now();
    send_alerts().await?;
    assert!(started.elapsed() < Duration::from_secs(35));
    let silent = NotificationChannel::find_or_fail(channel.id).await?;
    assert_eq!(
        silent.failure.as_deref(),
        Some("Server email tidak menjawab dalam 20 detik.")
    );

    let heard = heard.lock().expect("what was heard").clone();
    assert_eq!(heard.len(), 4, "{heard:#?}");
    // The refusing server hears no more after the first address that it refused...
    for conversation in &heard[..3] {
        let recipients: Vec<&str> = conversation
            .iter()
            .filter(|line| line.starts_with("RCPT TO:"))
            .map(String::as_str)
            .collect();
        assert_eq!(
            recipients,
            ["RCPT TO:<ops@example.com>", "RCPT TO:<oncall@example.com>"]
        );
    }
    assert_eq!(heard[3].last().map(String::as_str), Some("RCPT TO:<ops@example.com>"));

    let test = headers(&heard[0]);
    assert!(
        test.contains(&"Subject: Layer8: Tes dari Layer8".to_owned()),
        "{test:#?}"
    );
    assert!(heard[0].join("\n").contains("Ini cuma tes."));

    let named = headers(&heard[1]);
    assert!(
        named
            .iter()
            .any(|line| line.starts_with("Subject: Layer8: alfa.example")),
        "{named:#?}"
    );
    assert!(!named.iter().any(|line| line.starts_with("Bcc:")), "{named:#?}");

    let merged = headers(&heard[2]);
    assert!(
        merged.contains(&"Subject: Layer8: 2 peringatan".to_owned()),
        "{merged:#?}"
    );
    let body = heard[2].join("\n");
    assert!(
        body.contains("beta.example") && body.contains("Cloudflare utama"),
        "{body}"
    );

    Ok(())
}

/// Telegram and a webhook take a few at a time, because each may take seconds. Email takes everything that is
/// due, so that a busy minute makes one message.
#[laravel::test(app = app_with_smtp)]
async fn more_than_five_alerts_make_one_email(app: Application) -> laravel::Result<()> {
    let heard = serve_smtp(&app, vec![Mood::Takes, Mood::Takes]);
    add_email(&app, &User::factory().create().await?).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    let _queue = queue::fake();

    for index in 1..=7 {
        subscription(&format!("domain-{index}.example"), "2027-01-10").await?;
        send_alerts().await?;
    }
    app.travel(3.minutes());
    send_alerts().await?;
    tokio::time::sleep(Duration::from_millis(200)).await;

    let heard = heard.lock().expect("what was heard").clone();
    assert_eq!(heard.len(), 1, "{heard:#?}");
    assert!(headers(&heard[0]).contains(&"Subject: Layer8: 7 peringatan".to_owned()));
    let sendings = AlertSending::query().get().await?;
    assert_eq!(sendings.len(), 7);
    assert!(
        sendings
            .iter()
            .all(|sending| (sending.state, sending.attempts) == (SendingState::Sent, 1))
    );

    Ok(())
}

#[laravel::test(app = app_with_unreachable_mail)]
async fn a_mail_server_that_is_not_there_can_not_be_reached(app: Application) -> laravel::Result<()> {
    let channel = add_email(&app, &User::factory().create().await?).await?;
    app.travel_to(at("2026-12-24T03:00:00Z"));
    subscription("alfa.example", "2027-01-10").await?;

    send_alerts().await?;

    assert_eq!(
        NotificationChannel::find_or_fail(channel.id).await?.failure.as_deref(),
        Some("Server email tidak bisa dihubungi. Periksa MAIL_HOST dan MAIL_PORT.")
    );

    Ok(())
}

#[laravel::test(app = app_with_unreachable_mail)]
async fn addresses_are_checked(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    for (addresses, field, message) in [
        (
            json!(["ops@example.com\r\nBcc: evil@example.com"]),
            "addresses.0",
            "Alamat ke-1 bukan alamat email.",
        ),
        (
            json!(["ok@example.com", "ops@example.com, oncall@example.com"]),
            "addresses.1",
            "Alamat ke-2 bukan alamat email.",
        ),
        (
            json!(["Ops <ops@example.com>"]),
            "addresses.0",
            "Alamat ke-1 bukan alamat email.",
        ),
        (
            json!(["not an address"]),
            "addresses.0",
            "Alamat ke-1 bukan alamat email.",
        ),
        (
            json!(["ops@example.com", "ops@example.com"]),
            "addresses",
            "Tulis tiap alamat email sekali saja.",
        ),
        (json!([]), "addresses", "Alamat email wajib diisi."),
    ] {
        app.post("/notification-channels")
            .json(json!({ "name": "Tim ops", "kind": "email", "timezone": "Asia/Jakarta", "addresses": addresses }))
            .acting_as(&admin)
            .await
            .assert_invalid_messages(&[(field, message)]);
    }
    app.post("/channel-tests")
        .json(json!({ "kind": "email", "addresses": ["not an address"] }))
        .acting_as(&admin)
        .await
        .assert_invalid_messages(&[("addresses.0", "Alamat ke-1 bukan alamat email.")]);
    assert_eq!(NotificationChannel::query().count().await?, 0);

    Ok(())
}

#[laravel::test(app = app_with_unreachable_mail)]
async fn an_email_channel_that_this_key_can_not_read_takes_new_addresses(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let mut channel = add_email(&app, &admin).await?;
    update!(channel {
        settings: "written-with-a-key-that-is-gone"
    })
    .await?;
    let path = format!("/notification-channels/{}", channel.id);

    app.put(&path)
        .json(json!({ "name": "Tim ops", "timezone": "UTC" }))
        .acting_as(&admin)
        .await
        .assert_invalid(&["addresses"]);
    app.put(&path)
        .json(json!({ "name": "Tim ops", "timezone": "UTC", "addresses": ["ops@example.com"] }))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);

    let saved = NotificationChannel::find_or_fail(channel.id).await?;
    assert_eq!(saved.read_settings::<Mailbox>()?.addresses, ["ops@example.com"]);

    Ok(())
}

#[laravel::test]
async fn the_form_says_what_to_set_before_layer8_can_send_email(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.post("/notification-channels")
        .json(json!({ "name": "Tim ops", "kind": "email", "timezone": "Asia/Jakarta", "addresses": ["ops@example.com"] }))
        .acting_as(&admin)
        .await
        .assert_invalid_messages(&[(
            "addresses",
            "Layer8 belum bisa mengirim email. Isi MAIL_MAILER dan pengaturan MAIL_ lainnya di .env, lalu nyalakan ulang Layer8.",
        )]);
    app.post("/channel-tests")
        .json(json!({ "kind": "email", "timezone": "Asia/Jakarta", "addresses": ["ops@example.com"] }))
        .acting_as(&admin)
        .await
        .assert_invalid(&["addresses"]);

    Ok(())
}
