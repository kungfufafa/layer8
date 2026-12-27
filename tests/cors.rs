use app::models::{ApiToken, User};
use laravel::foundation::ApplicationBuilder;
use laravel::http::Method;
use laravel::testing::TestRequest;
use laravel::testing::prelude::*;

const ALLOWED: &str = "https://app.example.com";
const ALLOW_ORIGIN: &str = "access-control-allow-origin";

/// A route of `/api/v1` that answers without a token, so that these tests read CORS alone.
fn with_api(origins: &str) -> ApplicationBuilder {
    app::testing::configure()
        .with_env("CORS_ALLOWED_ORIGINS", origins)
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.get("/v1/probe", async || Json(json!({ "ok": true })));
            });
        })
}

fn named_origins() -> Application {
    with_api("https://app.example.com, HTTPS://Tools.Example.org:8443/").create()
}

fn no_origins() -> Application {
    with_api("").create()
}

fn preflight(app: &Application, path: &str, origin: &str) -> TestRequest {
    app.request(Method::OPTIONS, path)
        .header("origin", origin)
        .header("access-control-request-method", "POST")
        .header("access-control-request-headers", "authorization, content-type")
}

#[laravel::test(app = named_origins)]
async fn the_api_answers_the_origins_that_the_setting_names(app: Application) {
    app.get("/api/v1/probe")
        .header("origin", ALLOWED)
        .await
        .assert_ok()
        .assert_header(ALLOW_ORIGIN, ALLOWED)
        .assert_header_missing("access-control-allow-credentials");
    app.get("/api/v1/probe")
        .header("origin", "https://tools.example.org:8443")
        .await
        .assert_header(ALLOW_ORIGIN, "https://tools.example.org:8443");

    preflight(&app, "/api/v1/probe", ALLOWED)
        .await
        .assert_header(ALLOW_ORIGIN, ALLOWED)
        .assert_header_contains("access-control-allow-headers", "authorization");
}

#[laravel::test(app = named_origins)]
async fn a_script_in_an_allowed_origin_reads_with_its_token(app: Application) -> laravel::Result<()> {
    let (_, token) = ApiToken::issue(&User::factory().create().await?, "dasbor", None, None).await?;

    preflight(&app, "/api/v1/inventory", ALLOWED)
        .await
        .assert_header(ALLOW_ORIGIN, ALLOWED)
        .assert_header_contains("access-control-allow-headers", "authorization");
    app.get("/api/v1/inventory")
        .header("origin", ALLOWED)
        .token(&token)
        .await
        .assert_ok()
        .assert_header(ALLOW_ORIGIN, ALLOWED);
    app.get("/api/v1/inventory")
        .header("origin", ALLOWED)
        .await
        .assert_status(401)
        .assert_header(ALLOW_ORIGIN, ALLOWED);

    Ok(())
}

#[laravel::test(app = named_origins)]
async fn the_api_answers_no_other_origin(app: Application) {
    for origin in [
        "https://evil.example",
        "https://app.example.com.evil.example",
        "http://app.example.com",
        "https://tools.example.org",
        "null",
    ] {
        app.get("/api/v1/probe")
            .header("origin", origin)
            .await
            .assert_ok()
            .assert_header_missing(ALLOW_ORIGIN);
        preflight(&app, "/api/v1/probe", origin)
            .await
            .assert_header_missing(ALLOW_ORIGIN);
    }
}

#[laravel::test(app = named_origins)]
async fn pages_never_answer_another_origin(app: Application) {
    for path in ["/", "/login", "/setup", "/api/version", "/api/topology", "/api/v10"] {
        app.get(path)
            .header("origin", ALLOWED)
            .await
            .assert_header_missing(ALLOW_ORIGIN);
        preflight(&app, path, ALLOWED).await.assert_header_missing(ALLOW_ORIGIN);
    }
}

#[laravel::test(app = no_origins)]
async fn without_the_setting_no_origin_may_read_the_api(app: Application) {
    app.get("/api/v1/probe")
        .header("origin", ALLOWED)
        .await
        .assert_ok()
        .assert_header_missing(ALLOW_ORIGIN);
    preflight(&app, "/api/v1/probe", ALLOWED)
        .await
        .assert_header_missing(ALLOW_ORIGIN);
}

#[test]
fn layer8_refuses_to_start_with_an_origin_that_isnt_exact() {
    for origins in [
        "*",
        "https://*.example.com",
        "https://app.example.com, *",
        "app.example.com",
        "https://app.example.com/api",
        "https://app.example.com?x=1",
        "https://someone:secret@app.example.com",
        "ftp://app.example.com",
    ] {
        let error = with_api(origins)
            .try_create()
            .err()
            .unwrap_or_else(|| panic!("`{origins}` was accepted"))
            .to_string();

        assert!(error.contains("CORS_ALLOWED_ORIGINS"), "{error}");
    }

    let error = with_api("*").try_create().err().map(|error| error.to_string());
    assert!(error.is_some_and(|error| error.contains("lets any site read the API")));
}
