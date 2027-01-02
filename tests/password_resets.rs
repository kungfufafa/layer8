use std::sync::Mutex;

use app::actions::{confirm_two_factor, make_reset_link, start_two_factor};
use app::mail::PasswordResetLink;
use app::models::{PasswordReset, User};
use app::support::totp;
use app::testing::{stored_sessions, with_stored_sessions};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::{crypt, mail};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// The token of the link in a text. A page escapes some of the characters around it.
fn token_in(text: &str) -> String {
    let link = regex::Regex::new(
        r"reset-password(?:\?|\\u003[fF]|&#x3[fF];|&#63;)token(?:=|\\u003[dD]|&#x3[dD];|&#61;)([A-Za-z0-9_-]{43})",
    )
    .expect("a valid pattern");

    link.captures(text).expect("the link is shown")[1].to_owned()
}

async fn link_for(user: &User) -> laravel::Result<String> {
    Ok(token_in(&make_reset_link(user).await?.url))
}

async fn open(app: &Application, token: &str) -> TestResponse {
    app.get(format!("/reset-password?token={token}")).await
}

async fn choose(app: &Application, token: &str, password: &str) -> TestResponse {
    app.put("/reset-password")
        .json(json!({ "token": token, "password": password, "password_confirmation": password }))
        .await
}

async fn log_in(app: &Application, user: &User, password: &str) -> TestResponse {
    app.post("/login")
        .json(json!({ "email": user.email, "password": password, "remember": true }))
        .await
}

/// Turns two-factor login on, and returns the recovery codes.
async fn turn_on_two_factor(user: &User) -> laravel::Result<Vec<String>> {
    start_two_factor(user).await?;
    let pending = User::find_or_fail(user.id).await?;
    let secret = crypt::decrypt_string(pending.two_factor_secret.as_deref().unwrap_or_default())?;
    let step = u64::try_from(laravel::now().timestamp().as_second() / 30).unwrap_or_default();

    confirm_two_factor(&pending, &totp::code(&secret, step)?).await
}

#[laravel::test(app = with_stored_sessions)]
async fn an_admin_makes_a_link_that_lets_someone_choose_a_new_password(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let sari = User::factory().viewer().create().await?;

    let made = app
        .post(format!("/users/{}/password-reset", sari.id))
        .acting_as(&admin)
        .await;
    made.assert_ok()
        .assert_header_contains("cache-control", "no-store")
        .assert_json_path("user_id", sari.id)
        .assert_json_path("is_emailed", false)
        .assert_json_path("minutes", 30);
    let token = token_in(&made.text());
    assert!(stored_sessions().await?.iter().all(|stored| !stored.contains(&token)));
    let page = app.get("/users").acting_as(&admin).with_cookies_from(&made).await;
    assert!(!page.text().contains(&token));

    open(&app, &token)
        .await
        .assert_inertia()
        .component("PasswordReset/Edit")
        .equals("email", sari.email.as_str())
        .equals("token", token.as_str());
    assert!(
        stored_sessions().await?.iter().all(|stored| !stored.contains(&token)),
        "opening a reset link must not store the token in _previous.url"
    );
    choose(&app, &token, "kata sandi baru")
        .await
        .assert_redirect_to("/login")
        .assert_session_has("status", "Password sudah diganti. Masuk dengan password baru.");

    log_in(&app, &sari, "password").await.assert_invalid(&["email"]);
    log_in(&app, &sari, "kata sandi baru").await.assert_redirect_to("/");

    Ok(())
}

#[laravel::test(app = with_stored_sessions)]
async fn a_validation_error_or_reload_keeps_the_reset_form_open_without_storing_the_token(
    app: Application,
) -> laravel::Result<()> {
    let sari = User::factory().viewer().create().await?;
    let token = link_for(&sari).await?;

    let opened = open(&app, &token).await;
    opened.assert_ok();
    let page = opened.assert_inertia();
    let page_url = page.page().url.clone();
    let version = page.page().version.clone();
    assert_eq!(page_url, format!("/reset-password?token={token}"));
    page.equals("email", sari.email.as_str())
        .equals("token", token.as_str());
    for payload in stored_sessions().await? {
        assert!(!payload.contains(&token), "reset token rested in session: {payload}");
    }

    open(&app, &token)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("email", sari.email.as_str())
        .equals("token", token.as_str());

    let referer = format!("http://localhost{page_url}");
    let submitted = app
        .put("/reset-password")
        .with_cookies_from(&opened)
        .json(json!({
            "token": token,
            "password": "short",
            "password_confirmation": "short",
        }))
        .header("Accept", "text/html, application/xhtml+xml")
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .header("Referer", &referer)
        .await;
    submitted.assert_status(303);
    let location = submitted.header("location").expect("redirect location").to_owned();
    assert!(
        location.ends_with(&format!("/reset-password?token={token}")),
        "{location}"
    );

    let back = app
        .get(&location)
        .with_cookies_from(&submitted)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .await;
    back.assert_ok();
    back.assert_inertia()
        .equals("email", sari.email.as_str())
        .equals("token", token.as_str())
        .has("errors.password")
        .missing("errors.password_confirmation");

    let without_referer = app
        .put("/reset-password")
        .with_cookies_from(&back)
        .json(json!({
            "token": token,
            "password": "kata sandi baru",
            "password_confirmation": "tidak sama",
        }))
        .header("Accept", "text/html, application/xhtml+xml")
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .await;
    without_referer.assert_status(303);
    let location = without_referer
        .header("location")
        .expect("redirect location")
        .to_owned();
    assert!(
        location.ends_with(&format!("/reset-password?token={token}")),
        "{location}"
    );

    app.get(&location)
        .with_cookies_from(&without_referer)
        .header("X-Inertia", "true")
        .header("X-Inertia-Version", &version)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("email", sari.email.as_str())
        .equals("token", token.as_str())
        .has("errors.password_confirmation")
        .missing("errors.password");

    app.put("/reset-password")
        .json(json!({ "token": token, "password": "kata sandi baru" }))
        .await
        .assert_invalid(&["password_confirmation"])
        .assert_valid(&["password"]);

    for payload in stored_sessions().await? {
        assert!(!payload.contains(&token), "reset token rested in session: {payload}");
    }

    choose(&app, &token, "kata sandi baru")
        .await
        .assert_redirect_to("/login");

    Ok(())
}

#[laravel::test(app = with_stored_sessions)]
async fn encoded_and_uppercase_secret_query_names_never_rest_in_sessions(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let sari = User::factory().viewer().create().await?;
    let reset_token = link_for(&sari).await?;

    app.get(format!("/reset-password?%74oken={reset_token}"))
        .await
        .assert_ok()
        .assert_inertia()
        .equals("email", sari.email.as_str());

    let renewals_secret = "l8_percent_encoded_secret_12345";
    app.get(format!("/renewals?%74oken={renewals_secret}"))
        .await
        .assert_redirect();

    let oauth_upper = "oauth_uppercase_code_98765";
    let oauth_state = "oauth_state_667788";
    app.get(format!("/auth/google/callback?CODE={oauth_upper}&state={oauth_state}"))
        .await
        .assert_redirect();

    let oauth_logged_in = "oauth_secret_code_112233";
    app.get(format!("/auth/google/callback?code={oauth_logged_in}&state=mystate"))
        .acting_as(&admin)
        .await
        .assert_redirect();

    let guest_legit = app.get("/domains?q=password&page=2&sort=newest").await;
    guest_legit.assert_redirect_to("/login");
    let logged_in_legit = app
        .post("/login")
        .with_cookies_from(&guest_legit)
        .json(json!({ "email": admin.email, "password": "password" }))
        .await;
    let legit_location = logged_in_legit.header("location").unwrap_or_default().to_owned();
    assert!(
        legit_location.ends_with("/domains?q=password&page=2&sort=newest"),
        "{legit_location}"
    );

    let mixed_secret = "l8_strip_me_777";
    let guest_mixed = app
        .get(format!(
            "/domains?q=toko&token={mixed_secret}&key=key_value&signature=signed_value&sort=newest"
        ))
        .await;
    guest_mixed.assert_redirect_to("/login");
    let logged_in_mixed = app
        .post("/login")
        .with_cookies_from(&guest_mixed)
        .json(json!({ "email": admin.email, "password": "password" }))
        .await;
    let mixed_location = logged_in_mixed.header("location").unwrap_or_default().to_owned();
    assert!(
        mixed_location.ends_with("/domains?q=toko&sort=newest"),
        "{mixed_location}"
    );

    let sessions = stored_sessions().await?;
    assert!(!sessions.is_empty());
    for secret in [
        reset_token.as_str(),
        renewals_secret,
        oauth_upper,
        oauth_state,
        oauth_logged_in,
        mixed_secret,
    ] {
        for payload in &sessions {
            assert!(
                !payload.contains(secret),
                "secret {secret} rested in session: {payload}"
            );
        }
    }

    Ok(())
}

#[laravel::test]
async fn only_a_hash_of_the_link_is_kept(_app: Application) -> laravel::Result<()> {
    let sari = User::factory().viewer().create().await?;

    let token = link_for(&sari).await?;

    let reset = PasswordReset::query().first_or_fail().await?;
    assert_eq!(reset.user_id, sari.id);
    assert_eq!(reset.token_hash.len(), 64);
    assert!(!reset.token_hash.contains(&token));

    Ok(())
}

#[laravel::test]
async fn a_wrong_a_used_and_an_expired_link_look_the_same(app: Application) -> laravel::Result<()> {
    let sari = User::factory().viewer().create().await?;
    let budi = User::factory().viewer().create().await?;

    let used = link_for(&sari).await?;
    choose(&app, &used, "kata sandi baru")
        .await
        .assert_redirect_to("/login");
    let expired = link_for(&budi).await?;
    app.travel(31.minutes());
    let wrong = "A".repeat(43);

    for token in [&used, &expired, &wrong, &String::new()] {
        open(&app, token)
            .await
            .assert_inertia()
            .component("PasswordReset/Edit")
            .equals("email", json!(null))
            .equals("token", json!(null));
        choose(&app, token, "lagi kata sandi baru")
            .await
            .assert_invalid_messages(&[(
                "password",
                "Link ini sudah tidak bisa dipakai. Minta link baru ke admin.",
            )]);
    }
    log_in(&app, &budi, "password").await.assert_redirect_to("/");

    Ok(())
}

#[laravel::test]
async fn a_newer_link_replaces_the_older_one(app: Application) -> laravel::Result<()> {
    let sari = User::factory().viewer().create().await?;

    let older = link_for(&sari).await?;
    let newer = link_for(&sari).await?;

    choose(&app, &older, "kata sandi baru")
        .await
        .assert_invalid(&["password"]);
    choose(&app, &newer, "kata sandi baru")
        .await
        .assert_redirect_to("/login");
    assert_eq!(PasswordReset::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn one_link_brought_twice_at_once_resets_once(app: Application) -> laravel::Result<()> {
    let sari = User::factory().viewer().create().await?;
    let token = link_for(&sari).await?;

    let (first, second) = tokio::join!(
        choose(&app, &token, "kata sandi pertama"),
        choose(&app, &token, "kata sandi kedua"),
    );

    let worked = [&first, &second]
        .into_iter()
        .filter(|response| response.status().is_redirection())
        .count();
    assert_eq!(worked, 1, "{:?} {:?}", first.status(), second.status());

    Ok(())
}

#[laravel::test]
async fn a_reset_logs_out_every_session_and_remembered_login(app: Application) -> laravel::Result<()> {
    let sari = User::factory().viewer().create().await?;
    let elsewhere = log_in(&app, &sari, "password").await;
    app.get("/").with_cookies_from(&elsewhere).await.assert_ok();

    choose(&app, &link_for(&sari).await?, "kata sandi baru")
        .await
        .assert_redirect_to("/login");

    app.get("/")
        .with_cookies_from(&elsewhere)
        .await
        .assert_redirect_to("/login");

    Ok(())
}

#[laravel::test]
async fn two_factor_login_stays_on_after_a_reset(app: Application) -> laravel::Result<()> {
    let sari = User::factory().viewer().create().await?;
    turn_on_two_factor(&sari).await?;

    choose(&app, &link_for(&sari).await?, "kata sandi baru")
        .await
        .assert_redirect_to("/login");

    log_in(&app, &sari, "kata sandi baru")
        .await
        .assert_redirect_to("/two-factor-challenge");
    assert!(User::find_or_fail(sari.id).await?.has_two_factor());

    Ok(())
}

#[laravel::test]
async fn a_reset_ends_a_login_that_still_waits_for_its_code(app: Application) -> laravel::Result<()> {
    let sari = User::factory().viewer().create().await?;
    let codes = turn_on_two_factor(&sari).await?;
    let waiting = log_in(&app, &sari, "password").await;
    waiting.assert_redirect_to("/two-factor-challenge");

    choose(&app, &link_for(&sari).await?, "kata sandi baru")
        .await
        .assert_redirect_to("/login");

    app.post("/two-factor-challenge")
        .with_cookies_from(&waiting)
        .json(json!({ "recovery_code": codes[0] }))
        .await
        .assert_redirect_to("/login");

    Ok(())
}

#[laravel::test]
async fn a_link_stops_working_once_its_owner_changes_the_password(app: Application) -> laravel::Result<()> {
    let sari = User::factory().viewer().create().await?;
    let token = link_for(&sari).await?;

    app.put("/password")
        .acting_as(&sari)
        .json(json!({
            "current_password": "password",
            "password": "kata sandi baru",
            "password_confirmation": "kata sandi baru",
        }))
        .await
        .assert_valid(&[]);

    open(&app, &token).await.assert_inertia().equals("email", json!(null));

    Ok(())
}

#[laravel::test]
async fn opening_and_using_links_is_slowed_down(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;
    let wrong = "A".repeat(43);

    for _ in 0..5 {
        open(&app, &wrong).await.assert_ok();
        choose(&app, &wrong, "kata sandi baru")
            .await
            .assert_invalid(&["password"]);
    }

    open(&app, &wrong).await.assert_status(429);
    choose(&app, &wrong, "kata sandi baru").await.assert_status(429);

    Ok(())
}

fn app_with_mail() -> Application {
    app::testing::configure().with_env("MAIL_MAILER", "resend").create()
}

#[laravel::test(app = app_with_mail)]
async fn the_link_is_emailed_when_layer8_can_send_email(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let admin = User::factory().create().await?;
    let sari = User::factory().viewer().create().await?;

    let made = app
        .post(format!("/users/{}/password-reset", sari.id))
        .acting_as(&admin)
        .await;
    made.assert_json_path("is_emailed", true);

    let token = token_in(&made.text());
    mail.assert_queued_where::<PasswordResetLink>(|queued| {
        queued.has_to(&sari.email)
            && queued
                .mailable()
                .url
                .ends_with(&format!("/reset-password?token={token}"))
    });

    Ok(())
}

#[laravel::test]
async fn the_link_is_only_shown_without_email(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let admin = User::factory().create().await?;
    let sari = User::factory().viewer().create().await?;

    app.post(format!("/users/{}/password-reset", sari.id))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);

    mail.assert_queued_times::<PasswordResetLink>(0).assert_nothing_sent();

    Ok(())
}

fn app_with_unreachable_mail() -> Application {
    app::testing::configure()
        .with_envs([("MAIL_MAILER", "smtp"), ("MAIL_HOST", "127.0.0.1"), ("MAIL_PORT", "1")])
        .create()
}

#[laravel::test(app = app_with_unreachable_mail)]
async fn the_link_is_still_shown_when_the_email_fails(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let sari = User::factory().viewer().create().await?;

    let made = app
        .post(format!("/users/{}/password-reset", sari.id))
        .acting_as(&admin)
        .await;
    made.assert_json_path("is_emailed", false);

    choose(&app, &token_in(&made.text()), "kata sandi baru")
        .await
        .assert_redirect_to("/login");

    Ok(())
}

#[laravel::test]
async fn the_console_prints_a_link_for_an_admin_who_is_locked_out(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    let printed = app
        .command(&format!("user:reset-password {}", admin.email.to_uppercase()))
        .await;
    printed.assert_successful();
    let token = token_in(printed.output());

    choose(&app, &token, "kata sandi baru")
        .await
        .assert_redirect_to("/login");
    log_in(&app, &admin, "kata sandi baru").await.assert_redirect_to("/");

    app.command("user:reset-password nobody@example.com")
        .await
        .assert_failed()
        .assert_error_output_contains("Nobody uses this email address.");

    Ok(())
}

static SMTP_SERVER: Mutex<Option<std::net::TcpListener>> = Mutex::new(None);

fn app_with_smtp() -> Application {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().expect("an address").port().to_string();
    *SMTP_SERVER.lock().expect("the server") = Some(listener);

    app::testing::configure()
        .with_envs([
            ("MAIL_MAILER", "smtp"),
            ("MAIL_HOST", "127.0.0.1"),
            ("MAIL_PORT", port.as_str()),
            ("MAIL_ENCRYPTION", "none"),
            ("MAIL_USERNAME", "layer8"),
            ("MAIL_PASSWORD", "rahasia"),
        ])
        .create()
}

/// Answers like an SMTP server, and returns every line that it was sent.
async fn serve_smtp(listener: std::net::TcpListener) -> laravel::Result<Vec<String>> {
    listener.set_nonblocking(true)?;
    let (stream, _) = tokio::net::TcpListener::from_std(listener)?.accept().await?;
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    let mut heard = Vec::new();
    let mut in_data = false;

    writer.write_all(b"220 mail.example.com ESMTP\r\n").await?;
    while let Some(line) = lines.next_line().await? {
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
                writer.write_all(b"221 bye\r\n").await?;
                break;
            }
            _ if line.starts_with("EHLO") => b"250-mail.example.com\r\n250-AUTH LOGIN PLAIN\r\n250 8BITMIME\r\n",
            _ if line.starts_with("AUTH PLAIN") => b"235 welcome\r\n",
            _ => b"250 ok\r\n",
        };
        writer.write_all(reply).await?;
    }

    Ok(heard)
}

#[laravel::test(app = app_with_smtp)]
async fn the_link_is_emailed_through_an_smtp_server(_app: Application) -> laravel::Result<()> {
    let listener = SMTP_SERVER.lock().expect("the server").take().expect("a listener");
    let server = tokio::spawn(serve_smtp(listener));
    let sari = User::factory().viewer().create().await?;

    let token = link_for(&sari).await?;
    let heard = server.await.expect("the server ran")?;

    let credentials = BASE64.encode("\0layer8\0rahasia");
    assert!(heard.contains(&format!("AUTH PLAIN {credentials}")), "{heard:#?}");
    assert!(heard.contains(&format!("RCPT TO:<{}>", sari.email)), "{heard:#?}");
    let data = heard.join("\n").replace("=\n", "").replace("=3D", "=");
    assert!(data.contains(&format!("reset-password?token={token}")), "{data}");
    assert_eq!(heard.last().map(String::as_str), Some("QUIT"));

    Ok(())
}
