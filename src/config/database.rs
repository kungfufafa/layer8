use laravel::config::database::{Database, Source};
use laravel::config::{self, Env};

#[config::section]
fn database(env: &Env) -> Database {
    let mut database = Database::from_env(env);

    for connection in database.connections.values_mut() {
        let Source::Url(url) = &connection.source else {
            continue;
        };

        if url.starts_with("mysql:") || url.starts_with("mariadb:") {
            // Transactions see what others just saved, as in PostgreSQL, or saving at the same time fails...
            *connection = connection
                .clone()
                .initialize("SET SESSION TRANSACTION ISOLATION LEVEL READ COMMITTED");
        } else if url.starts_with("sqlite:") && !url.contains("busy_timeout=") {
            // SQLite lets one save write at a time, and not in the order that they came, so a few deletions at
            // once can keep another one waiting for longer than the usual 5 seconds...
            let separator = if url.contains('?') { '&' } else { '?' };
            connection.source = Source::Url(format!("{url}{separator}busy_timeout=20000"));
        }
    }

    database
}
