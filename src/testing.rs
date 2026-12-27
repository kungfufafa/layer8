use laravel::Application;
use laravel::foundation::ApplicationBuilder;

/// Create a fresh application for tests, reading `.env.testing` or `.env` with the overrides below.
pub fn create() -> Application {
    configure().create()
}

pub fn configure() -> ApplicationBuilder {
    without_rollback().refresh_database()
}

/// A database of its own next to the one of the other tests, without the transaction around each of those: for
/// one at an older schema, which a change of the schema commits on MySQL, or one that two connections share. On
/// SQLite it's a file in `dir`.
pub fn on_own_database(name: &str, dir: &str) -> Application {
    let url = std::env::var("DATABASE_URL").unwrap_or_default();
    let database = match url.rsplit_once('/') {
        Some((server, _)) if !url.starts_with("sqlite") => format!("{server}/layer8_{name}"),
        _ => {
            let file = std::path::Path::new(dir).join(format!("{name}.sqlite"));
            format!("sqlite://{}?mode=rwc", file.to_string_lossy().replace('\\', "/"))
        }
    };

    without_rollback().with_env("DATABASE_URL", database).create()
}

/// Commits what tests write, so that other programs such as the dump program of the database see it. Tests
/// that use it name a database of their own.
pub fn without_rollback() -> ApplicationBuilder {
    crate::configure().for_testing(env!("CARGO_MANIFEST_DIR")).with_envs([
        ("APP_ENV", "testing"),
        ("APP_DEBUG", "true"),
        ("BCRYPT_ROUNDS", "4"),
        ("BROADCAST_CONNECTION", "discard"),
        ("CACHE_STORE", "memory"),
        ("FEATURE_STORE", "memory"),
        ("INERTIA_SSR", "false"),
        ("MAIL_MAILER", "log"),
        ("OTEL_SDK_DISABLED", "true"),
        ("QUEUE_CONNECTION", "sync"),
        // A copy that someone installed on this computer must not get past the faked processes...
        ("RCLONE_PATH", "rclone"),
        ("SEARCH_ENGINE", "database"),
        ("SESSION_DRIVER", "memory"),
        ("SMS_SENDER", "log"),
        ("WORKFLOW_STORE", "memory"),
    ])
}

/// Keeps sessions in the `sessions` table, as a server does, to see what rests there between requests.
pub fn with_stored_sessions() -> Application {
    configure().with_env("SESSION_DRIVER", "database").create()
}

/// What the sessions in the `sessions` table hold, as they're written there.
pub async fn stored_sessions() -> laravel::Result<Vec<String>> {
    laravel::db::table("sessions").pluck::<String>("payload").await
}
