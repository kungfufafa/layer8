use laravel::cookie::EncryptCookies;
use laravel::foundation::ApplicationBuilder;
use laravel::http::client::Client;
use laravel::prelude::*;
use laravel::{inertia, model};

use crate::actions::keep_watch;
use crate::ai::wait_for_thinking;
use crate::config::services::Smtp;
use crate::http::SCOPE_COOKIE;
use crate::http::middleware::{
    HandleInertiaRequests, authorize_access, authorize_role, count_requests, forget_secret_intended, hide_secret_query,
    require_setup, show_held_query,
};
use crate::models::{Process, User};
use crate::routes;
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
    Application::configure()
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
            middleware.prepend(hide_secret_query);
            middleware.replace(EncryptCookies::except([SCOPE_COOKIE]));
            middleware.web(|web| {
                web.append(inertia::middleware(HandleInertiaRequests));
                web.append(require_setup);
                web.append(authorize_role);
                web.append(authorize_access);
                web.append(show_held_query);
                web.append(forget_secret_intended);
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
