use laravel::config::database::{Database, Source};
use laravel::config::{self, Env};

#[config::section]
fn database(env: &Env) -> Database {
    let mut database = Database::from_env(env);

    for connection in database.connections.values_mut() {
        // Transactions see what others just saved, as in PostgreSQL, or saving at the same time fails...
        if matches!(&connection.source, Source::Url(url) if url.starts_with("mysql:") || url.starts_with("mariadb:")) {
            *connection = connection
                .clone()
                .initialize("SET SESSION TRANSACTION ISOLATION LEVEL READ COMMITTED");
        }
    }

    database
}
