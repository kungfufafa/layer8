use std::future::IntoFuture;

use app::actions::{confirm_two_factor, start_two_factor};
use app::models::User;
use app::support::totp;
use app::testing::{stored_sessions, with_stored_sessions};
use laravel::crypt;
use laravel::model::update;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;

/// Turns two-factor login on for someone, with the secret and the recovery codes that they got.
async fn turn_on(user: &User) -> laravel::Result<(String, Vec<String>)> {
    start_two_factor(user).await?;
    let user = User::find_or_fail(user.id).await?;
    let secret = crypt::decrypt_string(user.two_factor_secret.as_deref().unwrap_or_default())?;
    let codes = confirm_two_factor(&user, &code(&secret, 0)).await?;

    Ok((secret, codes))
}

/// The code of a secret at the current step, or one before or after it.
fn code(secret: &str, offset: i64) -> String {
    let step = laravel::now().timestamp().as_second() / 30 + offset;

    totp::code(secret, u64::try_from(step).unwrap_or_default()).unwrap_or_default()
}

async fn log_in(app: &Application, user: &User) -> TestResponse {
    app.post("/login")
        .json(json!({ "email": user.email, "password": "password" }))
        .await
}

async fn answer(app: &Application, logged_in: &TestResponse, answer: serde_json::Value) -> TestResponse {
    app.post("/two-factor-challenge")
        .with_cookies_from(logged_in)
        .json(answer)
        .await
}

#[laravel::test]
async fn codes_are_those_of_rfc_6238(_app: Application) {
    let secret = b"12345678901234567890";

    for (time, expected) in [
        (59, 94_287_082),
        (1_111_111_109, 7_081_804),
        (1_111_111_111, 14_050_471),
        (1_234_567_890, 89_005_924),
        (2_000_000_000, 69_279_037),
        (20_000_000_000, 65_353_130),
    ] {
        assert_eq!(totp::hotp(secret, time / 30) % 100_000_000, expected, "at {time}");
    }
}

#[laravel::test(app = with_stored_sessions)]
async fn two_factor_login_is_on_after_the_password_and_one_code(app: Application) -> laravel::Result<()> {
    let user = User::factory().viewer().create().await?;

    app.post("/two-factor").acting_as(&user).await.assert_valid(&[]);
    let pending = User::find_or_fail(user.id).await?;
    let secret = crypt::decrypt_string(pending.two_factor_secret.as_deref().unwrap_or_default())?;
    let readable = totp::readable(&secret)?;
    app.get("/password/edit")
        .acting_as(&pending)
        .await
        .assert_inertia()
        .equals("two_factor.is_on", false)
        .equals("two_factor.setup.secret", readable.as_str())
        .has("two_factor.setup.qr_code");
    assert!(!serde_json::to_string(&pending)?.contains("two_factor_secret"));
    log_in(&app, &user).await.assert_redirect_to("/");

    let confirm = |password: &str, code: String| {
        app.put("/two-factor")
            .json(json!({ "current_password": password, "code": code }))
            .acting_as(&pending)
    };
    confirm("salah", code(&secret, 0))
        .await
        .assert_invalid(&["current_password"]);
    confirm("password", "000000".to_owned()).await.assert_invalid(&["code"]);
    let confirmed = confirm("password", code(&secret, 0)).await;
    confirmed
        .assert_ok()
        .assert_header_contains("cache-control", "no-store")
        .assert_json_count_at("recovery_codes", 8);
    let codes = shown_codes(&confirmed)?;
    assert!(
        stored_sessions()
            .await?
            .iter()
            .all(|stored| codes.iter().all(|code| !stored.contains(code)))
    );

    let user = User::find_or_fail(user.id).await?;
    assert!(user.has_two_factor());
    let page = app
        .get("/password/edit")
        .acting_as(&user)
        .with_cookies_from(&confirmed)
        .await;
    assert!(!page.text().contains(&readable));
    assert!(codes.iter().all(|code| !page.text().contains(code)));
    page.assert_inertia()
        .equals("two_factor.is_on", true)
        .equals("two_factor.setup", json!(null))
        .missing_flash("recovery_codes");

    Ok(())
}

#[laravel::test]
async fn turning_it_on_logs_out_every_other_device(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let remembered = async || {
        app.post("/login")
            .json(json!({ "email": user.email, "password": "password", "remember": true }))
            .await
    };
    let (here, elsewhere) = (remembered().await, remembered().await);
    app.get("/").with_cookies_from(&elsewhere).await.assert_ok();

    start_two_factor(&user).await?;
    let pending = User::find_or_fail(user.id).await?;
    let secret = crypt::decrypt_string(pending.two_factor_secret.as_deref().unwrap_or_default())?;
    let confirmed = app
        .put("/two-factor")
        .with_cookies_from(&here)
        .json(json!({ "current_password": "password", "code": code(&secret, 0) }))
        .await;
    confirmed.assert_valid(&[]);

    // Someone else may have been remembered there, with the password alone...
    app.get("/")
        .with_cookies_from(&elsewhere)
        .await
        .assert_redirect_to("/login");
    app.get("/").with_cookies_from(&confirmed).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn a_code_is_asked_after_the_password_and_works_once(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (secret, _) = turn_on(&user).await?;

    let logged_in = app
        .post("/login")
        .json(json!({ "email": user.email, "password": "password", "remember": true }))
        .await;
    logged_in.assert_redirect_to("/two-factor-challenge").assert_guest();
    app.get("/")
        .with_cookies_from(&logged_in)
        .await
        .assert_redirect_to("/login");
    app.get("/two-factor-challenge")
        .with_cookies_from(&logged_in)
        .await
        .assert_inertia()
        .component("TwoFactorChallenge");

    answer(&app, &logged_in, json!({ "code": "000000" }))
        .await
        .assert_invalid_messages(&[("code", "Kode ini salah.")])
        .assert_guest();
    // The code that turned it on was used already, so the next one counts...
    answer(&app, &logged_in, json!({ "code": code(&secret, 0) }))
        .await
        .assert_invalid(&["code"]);
    answer(&app, &logged_in, json!({ "code": code(&secret, 1) }))
        .await
        .assert_redirect_to("/")
        .assert_authenticated_as(&user);
    assert!(User::find_or_fail(user.id).await?.remember_token.is_some());

    let again = log_in(&app, &user).await;
    answer(&app, &again, json!({ "code": code(&secret, 1) }))
        .await
        .assert_invalid(&["code"])
        .assert_guest();

    Ok(())
}

#[laravel::test]
async fn a_wrong_password_looks_the_same_with_and_without_two_factor(app: Application) -> laravel::Result<()> {
    let with = User::factory().create().await?;
    let without = User::factory().create().await?;
    turn_on(&with).await?;

    let wrong = async |user: &User| {
        app.post("/login")
            .json(json!({ "email": user.email, "password": "salah" }))
            .await
    };
    let (with, without) = (wrong(&with).await, wrong(&without).await);

    assert_eq!(with.status(), without.status());
    assert_eq!(with.json(), without.json());
    with.assert_invalid_messages(&[("email", "Email atau password salah.")]);

    Ok(())
}

#[laravel::test]
async fn the_page_that_was_asked_for_comes_after_the_code(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (secret, _) = turn_on(&user).await?;

    let asked = app.get("/changes").await;
    asked.assert_redirect_to("/login");
    let logged_in = app
        .post("/login")
        .with_cookies_from(&asked)
        .json(json!({ "email": user.email, "password": "password" }))
        .await;
    logged_in.assert_redirect_to("/two-factor-challenge");

    answer(&app, &logged_in, json!({ "code": code(&secret, 1) }))
        .await
        .assert_redirect_to("/changes")
        .assert_authenticated_as(&user);

    Ok(())
}

#[laravel::test]
async fn the_code_has_to_come_within_minutes(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (secret, _) = turn_on(&user).await?;
    let logged_in = log_in(&app, &user).await;

    app.travel(6.minutes());

    answer(&app, &logged_in, json!({ "code": code(&secret, 0) }))
        .await
        .assert_redirect_to("/login")
        .assert_session_has("status", "Waktu untuk mengetik kodenya habis. Silakan masuk lagi.")
        .assert_guest();
    app.get("/two-factor-challenge")
        .with_cookies_from(&logged_in)
        .await
        .assert_redirect_to("/login");

    Ok(())
}

#[laravel::test]
async fn one_code_brought_twice_at_once_logs_in_once(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (secret, _) = turn_on(&user).await?;
    let (first, second) = (log_in(&app, &user).await, log_in(&app, &user).await);
    let code = code(&secret, 1);

    let (first, second) = tokio::join!(
        app.post("/two-factor-challenge")
            .with_cookies_from(&first)
            .json(json!({ "code": code }))
            .into_future(),
        app.post("/two-factor-challenge")
            .with_cookies_from(&second)
            .json(json!({ "code": code }))
            .into_future(),
    );

    let passed = [&first, &second]
        .iter()
        .filter(|response| response.status() == 302)
        .count();
    assert_eq!(passed, 1, "{} {}", first.status(), second.status());

    Ok(())
}

#[laravel::test]
async fn a_recovery_code_works_once(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (_, codes) = turn_on(&user).await?;
    let stored = User::find_or_fail(user.id)
        .await?
        .two_factor_recovery_codes
        .unwrap_or_default();
    assert!(codes.iter().all(|code| !stored.contains(code.as_str())));

    let logged_in = log_in(&app, &user).await;
    answer(&app, &logged_in, json!({ "recovery_code": codes[0].to_uppercase() }))
        .await
        .assert_redirect_to("/")
        .assert_authenticated_as(&user);

    let again = log_in(&app, &user).await;
    answer(&app, &again, json!({ "recovery_code": codes[0] }))
        .await
        .assert_invalid(&["recovery_code"])
        .assert_guest();
    answer(&app, &again, json!({ "recovery_code": codes[1] }))
        .await
        .assert_authenticated_as(&user);

    Ok(())
}

#[laravel::test]
async fn guessing_codes_is_slowed_down_also_after_starting_over(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (secret, _) = turn_on(&user).await?;
    let logged_in = log_in(&app, &user).await;

    for _ in 0..10 {
        answer(&app, &logged_in, json!({ "code": "000000" }))
            .await
            .assert_invalid_messages(&[("code", "Kode ini salah.")]);
    }
    answer(&app, &logged_in, json!({ "code": "000000" }))
        .await
        .assert_invalid_messages(&[("code", "Terlalu banyak percobaan masuk")]);

    let again = log_in(&app, &user).await;
    again.assert_redirect_to("/two-factor-challenge");
    answer(&app, &again, json!({ "code": code(&secret, 1) }))
        .await
        .assert_invalid(&["code"])
        .assert_guest();

    // Someone else from the same address isn't held up by it yet...
    let other = User::factory().create().await?;
    let (other_secret, _) = turn_on(&other).await?;
    let other_logged_in = log_in(&app, &other).await;
    answer(&app, &other_logged_in, json!({ "code": code(&other_secret, 1) }))
        .await
        .assert_authenticated_as(&other);

    Ok(())
}

#[laravel::test]
async fn codes_are_never_kept_as_old_input(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    turn_on(&user).await?;
    let logged_in = log_in(&app, &user).await;

    app.post("/two-factor-challenge")
        .with_cookies_from(&logged_in)
        .from("/two-factor-challenge")
        .form([("code", "123456"), ("recovery_code", "abcde-fghij")])
        .await
        .assert_redirect_back()
        .assert_session_missing_input("code")
        .assert_session_missing_input("recovery_code");

    Ok(())
}

#[laravel::test]
async fn a_secret_that_cant_be_read_lets_nobody_in_with_a_code(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (secret, codes) = turn_on(&user).await?;
    // As if APP_KEY changed...
    let mut changed = User::find_or_fail(user.id).await?;
    update!(changed {
        two_factor_secret: Some("eyJpdiI6ImZyb20gYW5vdGhlciBrZXkifQ==".to_owned())
    })
    .await?;

    let logged_in = log_in(&app, &user).await;
    logged_in.assert_redirect_to("/two-factor-challenge");
    answer(&app, &logged_in, json!({ "code": code(&secret, 1) }))
        .await
        .assert_invalid_messages(&[("code", "Layer8 tidak bisa membaca")])
        .assert_guest();
    answer(&app, &logged_in, json!({ "recovery_code": codes[0] }))
        .await
        .assert_authenticated_as(&user);

    Ok(())
}

#[laravel::test]
async fn an_admin_or_the_console_turns_it_off_for_someone(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let editor = User::factory().editor().create().await?;
    let user = User::factory().create().await?;
    turn_on(&user).await?;

    app.get("/users")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .first("users", |first| first.etc());
    app.delete(format!("/users/{}/two-factor", user.id))
        .acting_as(&editor)
        .await
        .assert_forbidden();
    app.delete(format!("/users/{}/two-factor", user.id))
        .acting_as(&admin)
        .await
        .assert_valid(&[]);
    assert!(!User::find_or_fail(user.id).await?.has_two_factor());
    log_in(&app, &user)
        .await
        .assert_redirect_to("/")
        .assert_authenticated_as(&user);

    turn_on(&admin).await?;
    app.delete(format!("/users/{}/two-factor", admin.id))
        .acting_as(&admin)
        .await
        .assert_forbidden();
    app.command("user:reset-two-factor")
        .expects_question("Email address", &admin.email)
        .await
        .assert_successful();
    assert!(!User::find_or_fail(admin.id).await?.has_two_factor());

    Ok(())
}

/// The recovery codes that a response shows.
fn shown_codes(response: &TestResponse) -> laravel::Result<Vec<String>> {
    let shown: serde_json::Value = serde_json::from_str(&response.text())?;

    Ok(serde_json::from_value(shown["recovery_codes"].clone())?)
}

#[laravel::test]
async fn someone_turns_it_off_or_renews_their_codes_with_their_password(app: Application) -> laravel::Result<()> {
    let user = User::factory().viewer().create().await?;
    let (_, old_codes) = turn_on(&user).await?;
    let user = User::find_or_fail(user.id).await?;

    let renewed = app
        .post("/two-factor/recovery-codes")
        .json(json!({ "current_password": "password" }))
        .acting_as(&user)
        .await;
    renewed
        .assert_ok()
        .assert_header_contains("cache-control", "no-store")
        .assert_json_count_at("recovery_codes", 8);
    assert!(!shown_codes(&renewed)?.contains(&old_codes[0]));
    let logged_in = log_in(&app, &user).await;
    answer(&app, &logged_in, json!({ "recovery_code": old_codes[0] }))
        .await
        .assert_invalid(&["recovery_code"]);

    app.delete("/two-factor")
        .json(json!({ "current_password": "salah" }))
        .acting_as(&user)
        .await
        .assert_invalid(&["current_password"]);
    assert!(User::find_or_fail(user.id).await?.has_two_factor());
    app.delete("/two-factor")
        .json(json!({ "current_password": "password" }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    assert!(!User::find_or_fail(user.id).await?.has_two_factor());

    Ok(())
}
