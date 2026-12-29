//! Redacts secret-bearing request paths (such as `/reset-password/<token>`) before log lines are written.

use std::fmt;
use std::io::{self, Write};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

use laravel::config::Config;
use laravel::config::logging::{Destination, LogChannel, LogFormat};
use laravel::foundation::LogLayers;
use laravel::time::Timestamp;
use regex::{Captures, Regex};
use serde_json::{Map, Value};
use tracing::{Event, Subscriber};
use tracing_appender::rolling::{self, RollingFileAppender, Rotation};
use tracing_subscriber::field::{RecordFields, Visit};
use tracing_subscriber::filter::FilterExt;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields, FormattedFields, MakeWriter};
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::{EnvFilter, Layer};

static RESET_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(/reset-password/)([^\s/?#\x22'\\]+)").expect("the pattern is valid"));
static TOKEN_SEGMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"/([A-Za-z0-9_-]{24,})").expect("the pattern is valid"));

/// Moves stderr, stdout, and daily channels out of framework defaults so they run with path redaction.
pub fn take_channels(channels: &mut Vec<LogChannel>) -> Vec<LogChannel> {
    let mut taken = Vec::new();
    let mut kept = Vec::new();

    for channel in channels.drain(..) {
        match channel.destination {
            Destination::Stderr | Destination::Stdout | Destination::Daily => taken.push(channel),
            _ => kept.push(channel),
        }
    }

    *channels = kept;
    taken
}

pub fn install(layers: &mut LogLayers, config: &Config, channels: Vec<LogChannel>) {
    for channel in channels {
        let level = channel.level.as_ref().unwrap_or(&config.logging.level).as_str();
        let format = channel.format.unwrap_or(config.logging.format);
        let filter = EnvFilter::new(level).or(tracing_subscriber::filter::filter_fn(|metadata| {
            metadata.is_span() && metadata.name() == "request"
        }));

        match channel.destination {
            Destination::Stderr => {
                layers.layer(
                    tracing_subscriber::fmt::layer()
                        .with_writer(io::stderr)
                        .fmt_fields(RedactingFields)
                        .event_format(RedactingFormat { format })
                        .with_filter(filter),
                );
            }
            Destination::Stdout => {
                layers.layer(
                    tracing_subscriber::fmt::layer()
                        .with_writer(io::stdout)
                        .fmt_fields(RedactingFields)
                        .event_format(RedactingFormat { format })
                        .with_filter(filter),
                );
            }
            Destination::Daily => {
                let path = config.app.base_path.join(&config.logging.path);
                let _ = std::fs::create_dir_all(&path);
                if let Ok(appender) = rolling::Builder::new()
                    .rotation(Rotation::DAILY)
                    .filename_prefix("laravel")
                    .filename_suffix("log")
                    .max_log_files(config.logging.days)
                    .build(&path)
                {
                    layers.layer(
                        tracing_subscriber::fmt::layer()
                            .with_writer(SyncFileWriter(Arc::new(Mutex::new(appender))))
                            .fmt_fields(RedactingFields)
                            .event_format(RedactingFormat { format })
                            .with_filter(filter),
                    );
                }
            }
            _ => {}
        }
    }
}

/// Replaces tokens in unknown paths such as `/reset-password/<token>` before any log output is written.
pub fn redact_paths(text: &str) -> String {
    let text = RESET_PATH.replace_all(text, "${1}[redacted]");

    TOKEN_SEGMENT
        .replace_all(&text, |captures: &Captures<'_>| {
            let segment = &captures[1];
            if looks_like_token(segment) {
                "/[redacted]".to_owned()
            } else {
                captures[0].to_owned()
            }
        })
        .into_owned()
}

fn looks_like_token(segment: &str) -> bool {
    let has_upper = segment.bytes().any(|b| b.is_ascii_uppercase());
    let has_lower = segment.bytes().any(|b| b.is_ascii_lowercase());
    let has_digit = segment.bytes().any(|b| b.is_ascii_digit());
    let classes = usize::from(has_upper) + usize::from(has_lower) + usize::from(has_digit);

    segment.len() >= 32 || (segment.len() >= 24 && classes >= 2)
}

#[derive(Clone)]
struct SyncFileWriter(Arc<Mutex<RollingFileAppender>>);

struct LockedFileWriter(Arc<Mutex<RollingFileAppender>>);

impl<'a> MakeWriter<'a> for SyncFileWriter {
    type Writer = LockedFileWriter;

    fn make_writer(&'a self) -> Self::Writer {
        LockedFileWriter(Arc::clone(&self.0))
    }
}

impl Write for LockedFileWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut guard = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut guard = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.flush()
    }
}

struct RedactingFields;

impl<'writer> FormatFields<'writer> for RedactingFields {
    fn format_fields<R: RecordFields>(&self, mut writer: Writer<'writer>, fields: R) -> fmt::Result {
        let mut map = Map::new();
        fields.record(&mut JsonFieldVisitor(&mut map));
        let json = serde_json::to_string(&Value::Object(map)).map_err(|_| fmt::Error)?;
        writer.write_str(&json)
    }

    fn add_fields(
        &self,
        current: &'writer mut FormattedFields<Self>,
        fields: &tracing::span::Record<'_>,
    ) -> fmt::Result {
        let mut map = serde_json::from_str::<Map<String, Value>>(&current.fields).unwrap_or_default();
        fields.record(&mut JsonFieldVisitor(&mut map));
        current.fields = serde_json::to_string(&Value::Object(map)).map_err(|_| fmt::Error)?;
        Ok(())
    }
}

struct RedactingFormat {
    format: LogFormat,
}

impl<S, N> FormatEvent<S, N> for RedactingFormat
where
    S: Subscriber + for<'span> LookupSpan<'span>,
    N: for<'writer> FormatFields<'writer> + 'static,
{
    fn format_event(&self, ctx: &FmtContext<'_, S, N>, mut writer: Writer<'_>, event: &Event<'_>) -> fmt::Result {
        let metadata = event.metadata();
        let now = Timestamp::try_from(SystemTime::now())
            .unwrap_or(Timestamp::UNIX_EPOCH)
            .strftime("%Y-%m-%dT%H:%M:%S%.6fZ")
            .to_string();

        let mut fields = Map::new();
        event.record(&mut JsonFieldVisitor(&mut fields));
        let message = fields
            .remove("message")
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default();

        let mut request = Map::new();
        if let Some(scope) = ctx.event_scope() {
            for span in scope.from_root() {
                if span.name() == "request"
                    && let Some(stored) = span.extensions().get::<FormattedFields<N>>()
                    && let Ok(parsed) = serde_json::from_str::<Map<String, Value>>(&stored.fields)
                {
                    for key in ["id", "method", "path", "route"] {
                        if let Some(value) = parsed.get(key) {
                            request.insert(key.to_owned(), value.clone());
                        }
                    }
                }
            }
        }

        match self.format {
            LogFormat::Json => {
                let level = match *metadata.level() {
                    tracing::Level::TRACE => "trace",
                    tracing::Level::DEBUG => "debug",
                    tracing::Level::INFO => "info",
                    tracing::Level::WARN => "warning",
                    tracing::Level::ERROR => "error",
                };
                let mut line = Map::new();
                line.insert("time".into(), Value::String(now));
                line.insert("level".into(), Value::String(level.to_owned()));
                line.insert("message".into(), Value::String(message));
                line.insert("target".into(), Value::String(metadata.target().to_owned()));
                if !request.is_empty() {
                    line.insert("request".into(), Value::Object(request));
                }
                if !fields.is_empty() {
                    line.insert("fields".into(), Value::Object(fields));
                }
                let context = laravel::context::Context::current()
                    .map(|_| laravel::context::all())
                    .unwrap_or_default();
                if !context.is_empty() {
                    let context: Map<String, Value> = context.into_iter().collect();
                    line.insert("context".into(), Value::Object(context));
                }

                writeln!(writer, "{}", Value::Object(line))
            }
            LogFormat::Text => {
                write!(writer, "{now} {:>5} ", metadata.level())?;
                if !request.is_empty() {
                    write!(writer, "request{{")?;
                    for (index, (key, value)) in request.iter().enumerate() {
                        if index > 0 {
                            write!(writer, " ")?;
                        }
                        write!(writer, "{key}={value}")?;
                    }
                    write!(writer, "}}: ")?;
                }
                write!(writer, "{}: {message}", metadata.target())?;
                for (key, value) in &fields {
                    write!(writer, " {key}={value}")?;
                }
                writeln!(writer)
            }
        }
    }
}

struct JsonFieldVisitor<'a>(&'a mut Map<String, Value>);

impl JsonFieldVisitor<'_> {
    fn insert(&mut self, field: &tracing::field::Field, value: Value) {
        let name = field.name();
        if name.starts_with("log.")
            || name.starts_with("otel.")
            || name.starts_with("sentry.")
            || name.starts_with("http.")
            || name.starts_with("url.")
        {
            return;
        }
        let name = name.strip_prefix("r#").unwrap_or(name);
        let value = match value {
            Value::String(text) => Value::String(redact_paths(&text)),
            other => other,
        };
        self.0.insert(name.to_owned(), value);
    }
}

impl Visit for JsonFieldVisitor<'_> {
    fn record_f64(&mut self, field: &tracing::field::Field, value: f64) {
        self.insert(field, Value::from(value));
    }

    fn record_i64(&mut self, field: &tracing::field::Field, value: i64) {
        self.insert(field, Value::from(value));
    }

    fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
        self.insert(field, Value::from(value));
    }

    fn record_bool(&mut self, field: &tracing::field::Field, value: bool) {
        self.insert(field, Value::from(value));
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.insert(field, Value::String(value.to_owned()));
    }

    fn record_error(&mut self, field: &tracing::field::Field, value: &(dyn std::error::Error + 'static)) {
        self.insert(field, Value::String(value.to_string()));
    }

    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn fmt::Debug) {
        self.insert(field, Value::String(format!("{value:?}")));
    }
}
