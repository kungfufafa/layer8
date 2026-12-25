use laravel::foundation::ApplicationBuilder;
use laravel::http::client::Client;
use laravel::{Application, inertia, model};

use crate::ai::wait_for_thinking;
use crate::http::middleware::{HandleInertiaRequests, authorize_role, require_setup};
use crate::models::User;
use crate::routes;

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
        })
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .channels(routes::channels::routes)
                .health("/up");
        })
        .with_middleware(|middleware, _| {
            middleware.trust_proxies(PROXIES);
            middleware.web(|web| {
                web.append(inertia::middleware(HandleInertiaRequests));
                web.append(require_setup);
                web.append(authorize_role);
            });
        })
        .with_errors(|errors, _| {
            errors.dont_flash([
                "token",
                "api_key",
                "secret_access_key",
                "client_secret",
                "config",
                "code",
                "recovery_code",
            ]);
        })
}

pub fn create() -> Application {
    configure().create()
}
