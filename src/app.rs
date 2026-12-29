use std::sync::{Arc, Mutex};

use laravel::foundation::ApplicationBuilder;
use laravel::http::client::Client;
use laravel::prelude::*;
use laravel::{inertia, model};

use crate::actions::keep_watch;
use crate::ai::wait_for_thinking;
use crate::config::services::Smtp;
use crate::http::middleware::{
    HandleInertiaRequests, authorize_access, authorize_role, count_requests, require_setup, strip_query_secrets,
};
use crate::models::{Process, User};
use crate::routes;
use crate::support::logging;
use crate::support::smtp::SmtpTransport;

/// The machine itself and private networks, where a reverse proxy or a container calls from.
const PROXIES: [&str; 6] = [
    "127.0.0.0/8",
    "::1",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "fc00::/7",
];

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    let log_channels = Arc::new(Mutex::new(Vec::new()));
    let saved_channels = Arc::clone(&log_channels);

    Application::configure()
        .with_config(move |config, _| {
            *saved_channels.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                logging::take_channels(&mut config.logging.channels);
        })
        .with_logging(move |layers, config| {
            let channels = std::mem::take(&mut *log_channels.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
            logging::install(layers, config, channels);
        })
        .with_migrations(migrations())
        .with_schema(laravel::db::schema!("database/schema"))
        .with_services(|app| {
            app.instance(Client::new().before_sending(wait_for_thinking));
            app.mail().extend("smtp", async |app, _mailer| {
                Ok(SmtpTransport {
                    smtp: app.config().section::<Smtp>().clone(),
                })
            });
        })
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .routes(routes::calendar::routes)
                .channels(routes::channels::routes)
                .routes(routes::metrics::routes)
                .health("/up");
        })
        .with_middleware(|middleware, _| {
            middleware.trust_proxies(PROXIES);
            middleware.prepend(count_requests);
            middleware.web(|web| {
                web.prepend(laravel::http::layer(laravel::axum::middleware::from_fn(
                    strip_query_secrets,
                )));
                web.append(inertia::middleware(HandleInertiaRequests));
                web.append(require_setup);
                web.append(authorize_role);
                web.append(authorize_access);
            });
        })
        .with_ticks(|ticks, _| {
            ticks
                .every(1.minutes(), async || keep_watch(Process::Web).await)
                .name("watch-from-web")
                .immediately()
                .when(|host| host.is_server());
            ticks
                .every(1.minutes(), async || keep_watch(Process::Worker).await)
                .name("watch-from-worker")
                .immediately()
                .when(|host| host.is_worker());
        })
        .with_errors(|errors, _| {
            errors.dont_flash([
                "token",
                "api_key",
                "secret_access_key",
                "client_secret",
                "secret",
                "url",
                "config",
                "code",
                "recovery_code",
            ]);
        })
}

pub fn create() -> Application {
    configure().create()
}
