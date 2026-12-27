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
    /// How large a file that someone uploads to a storage may be, in megabytes.
    #[env("STORAGE_UPLOAD_LIMIT_MB", default = 1024)]
    pub upload_limit_mb: u64,
}

/// The SMTP server that sends email when `MAIL_MAILER=smtp`.
#[derive(Debug, Clone, Section)]
pub struct Smtp {
    #[env("MAIL_HOST", default = "127.0.0.1")]
    pub host: String,
    #[env("MAIL_PORT", default = 587)]
    pub port: u16,
    #[env("MAIL_USERNAME")]
    pub username: Option<String>,
    #[env("MAIL_PASSWORD")]
    pub password: Option<String>,
    /// `tls` from the start, `starttls` after asking, or `none`.
    #[env("MAIL_ENCRYPTION", default = "starttls")]
    pub encryption: String,
}

/// What Prometheus sends to read `/metrics`, which stays closed without it.
#[derive(Clone, Section)]
pub struct Metrics {
    #[env("METRICS_TOKEN")]
    pub token: Option<String>,
}
