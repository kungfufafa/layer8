use laravel::config::app::App;
use laravel::config::{self, Env};

#[config::section]
fn app(env: &Env) -> App {
    App {
        // The pages are only written in Indonesian, so the server's messages are too by default...
        locale: env.get("APP_LOCALE").unwrap_or_else(|| "id".to_owned()),
        ..App::from_env(env)
    }
}
