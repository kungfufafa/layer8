use laravel::config::Section;

#[derive(Debug, Clone, Section)]
pub struct Sentry {
    #[env("SENTRY_DSN")]
    pub dsn: Option<String>,
}

#[derive(Debug, Clone, Section)]
pub struct Rclone {
    /// The `rclone` program to run instead of the one on the `PATH` or the copy that Layer8 installs.
    #[env("RCLONE_PATH")]
    pub path: Option<String>,
}
