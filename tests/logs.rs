//! What Layer8 writes to its logs for requests that carry a secret, in both formats.

use std::path::{Path, PathBuf};
use std::process::Command;

use app::actions::make_reset_link;
use app::models::User;
use app::support::telegram;
use laravel::http::client;
use laravel::testing::prelude::*;

/// The folder where the requests below write their logs and the secrets they sent.
const FOLDER: &str = "LAYER8_TEST_LOGS";
const PASSWORD: &str = "kata-sandi-yang-dicari";
const BOT_TOKEN: &str = "123456:bot-token-yang-dicari";
const OAUTH_CODE: &str = "kode-oauth-yang-dicari";

fn logged() -> Application {
    let logs = PathBuf::from(std::env::var(FOLDER).unwrap_or_default()).join("logs");

    app::testing::configure()
        .with_envs([("LOG_CHANNEL", "daily"), ("LOG_LEVEL", "trace")])
        .with_config(move |config, _| config.logging.path = logs)
        .create()
}

#[laravel::test(app = logged)]
#[ignore = "no_line_that_a_request_logs_holds_its_secrets runs it with a logger of its own"]
async fn send_requests_that_carry_secrets(app: Application) -> laravel::Result<()> {
    let logs = app.init_logging().expect("the logger is the first of this process");
    // Background tasks (such as database pool connections) emit tracing events outside Application::scope.
    std::thread::spawn(|| tracing::info!("background log outside application context"))
        .join()
        .expect("logging outside application context does not panic");
    let _http = client::fake().with("api.telegram.org/*", json!({ "ok": true, "result": [] }));
    let admin = User::factory().create().await?;
    let sari = User::factory().viewer().create().await?;
    let url = make_reset_link(&sari).await?.url;
    let token = url
        .split_once("token=")
        .map(|(_, token)| token.to_owned())
        .unwrap_or_default();
    let mut secrets = vec![
        token.clone(),
        PASSWORD.to_owned(),
        BOT_TOKEN.to_owned(),
        OAUTH_CODE.to_owned(),
    ];

    app.get(format!("/reset-password?token={token}")).await.assert_ok();
    app.put("/reset-password")
        .json(json!({ "token": token, "password": PASSWORD, "password_confirmation": "lain" }))
        .await
        .assert_invalid(&["password_confirmation"]);
    app.put("/reset-password")
        .json(json!({ "token": token, "password": PASSWORD, "password_confirmation": PASSWORD }))
        .await
        .assert_redirect_to("/login");
    app.get(format!("/reset-password?token={token}")).await.assert_ok();
    app.post("/login")
        .json(json!({ "email": sari.email, "password": PASSWORD }))
        .await
        .assert_redirect_to("/");
    app.get(format!("/auth/google/callback?code={OAUTH_CODE}&state={OAUTH_CODE}"))
        .acting_as(&admin)
        .await;
    app.get(format!("/nowhere?token={token}")).await.assert_not_found();
    app.get(format!("/reset-password/{token}")).await.assert_not_found();
    app.get(format!("/nowhere/{token}")).await.assert_not_found();
    let calendar = app.post("/calendar-feed").acting_as(&sari).await.json()["url"]
        .as_str()
        .and_then(|url| url.split_once("token="))
        .map(|(_, token)| token.to_owned())
        .unwrap_or_default();
    app.get(format!("/calendar.ics?token={calendar}")).await.assert_ok();
    app.get(format!("/calendar.ics?token={calendar}x"))
        .await
        .assert_not_found();
    secrets.push(calendar);
    let _ = telegram::known_chats(BOT_TOKEN).await;

    let second = make_reset_link(&sari).await?.url;
    secrets.push(
        second
            .split_once("token=")
            .map(|(_, token)| token.to_owned())
            .unwrap_or_default(),
    );
    std::fs::write(folder().join("secrets"), secrets.join("\n"))?;
    drop(logs);

    Ok(())
}

fn folder() -> PathBuf {
    PathBuf::from(std::env::var(FOLDER).unwrap_or_default())
}

fn lines_in(logs: &Path) -> Vec<String> {
    let mut lines = Vec::new();
    for file in std::fs::read_dir(logs).expect("the logs were written") {
        let text = std::fs::read_to_string(file.expect("a log file").path()).expect("a readable log file");
        lines.extend(text.lines().map(str::to_owned));
    }

    lines
}

#[test]
fn no_line_that_a_request_logs_holds_its_secrets() {
    for format in ["text", "json"] {
        let folder = tempfile::tempdir().expect("a folder");
        let run = Command::new(std::env::current_exe().expect("this test binary"))
            .args([
                "send_requests_that_carry_secrets",
                "--exact",
                "--ignored",
                "--test-threads=1",
            ])
            .env(FOLDER, folder.path())
            .env("LOG_FORMAT", format)
            .output()
            .expect("the requests ran");
        assert!(
            run.status.success(),
            "{}{}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );

        let lines = lines_in(&folder.path().join("logs"));
        let secrets = std::fs::read_to_string(folder.path().join("secrets")).expect("the secrets");
        for request in [
            "GET /reset-password 200",
            "PUT /reset-password 422",
            "PUT /reset-password 302",
            "POST /login 302",
            "GET /auth/google/callback 302",
            "GET /nowhere 404",
            "GET /reset-password/[redacted] 404",
            "GET /nowhere/[redacted] 404",
            "POST /calendar-feed 200",
            "GET /calendar.ics 200",
            "GET /calendar.ics 404",
            "POST https://api.telegram.org 200",
        ] {
            assert!(
                lines.iter().any(|line| line.contains(request)),
                "{format}: no line for {request}"
            );
        }

        for line in &lines {
            for secret in secrets.lines() {
                assert!(!line.contains(secret), "{format}: `{secret}` is in {line}");
            }
            if format == "json" {
                let entry: serde_json::Value = serde_json::from_str(line).expect("one JSON object per line");
                assert!(entry["level"].is_string() && entry["message"].is_string(), "{line}");
            }
        }
    }
}

/// The logs write the path of every request, so a secret goes into the query or the body instead. A
/// parameter that binds a model by its id, such as `{api_token:id}`, holds no secret.
#[laravel::test]
async fn no_route_takes_a_secret_in_its_path(app: Application) {
    let parameter = regex::Regex::new(r"\{\*?(\w+)(?::(\w+))?\}").expect("a valid pattern");
    let secret = regex::Regex::new(r"token|secret|key|code|signature|password").expect("a valid pattern");

    let routes: Vec<_> = app
        .routes()
        .iter()
        .map(|route| route.uri.clone())
        .filter(|uri| {
            parameter.captures_iter(uri).any(|parameter| match parameter.get(2) {
                Some(column) if column.as_str() == "id" => false,
                Some(column) => secret.is_match(&parameter[1]) || secret.is_match(column.as_str()),
                None => secret.is_match(&parameter[1]),
            })
        })
        .collect();

    assert!(
        routes.is_empty(),
        "Take these secrets from the query instead: {routes:#?}"
    );
}
