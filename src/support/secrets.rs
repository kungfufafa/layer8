use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

const NAME: &str = r"(password|passwd|sandi|secret|api[\s_-]?key|token|private[\s_-]?key)";

static SECRET_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"(?i){NAME}|pwd|credential|authorization|access[\s_-]?key")).expect("the pattern is valid")
});

static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    // With words in between, it's only a secret when it looks like one, and not a place such as "1Password"...
    let sentence = r"\w*(\s+\w+){0,3}\s*[:=]\s*[^\s/]*[a-z][^\s/]*\d";

    Regex::new(&format!(
        r"(?i){NAME}\s*[:=]\s*\S+|{NAME}{sentence}|BEGIN [A-Z ]*PRIVATE KEY"
    ))
    .expect("the pattern is valid")
});

/// What looks like a credential when it's kept out of sight, where hiding too much costs little.
static CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)[a-z][a-z0-9+.-]*://[^\s/:@]+:[^\s/@]+@",
        r"|(password|passwd|pwd|sandi|secret|token|api[_-]?key|access[_-]?key|authorization)\w*\s*[:=]\s*\S",
        r"|\b(pass|pw|key|auth)\s*[:=]\s*\S",
        r"|(^|\s)(-p\S|--password\b)",
        r"|\bbearer\s+[a-z0-9._~+/=-]{8,}",
        r"|\b(ssh-(rsa|dss|ed25519)|ecdsa-sha2-\S+)\s+AAAA",
        r"|\beyJ[a-z0-9_-]{8,}\.[a-z0-9_-]+",
        r"|https?://\S*/[a-z0-9_]{20,}",
        r"|BEGIN [A-Z ]*PRIVATE KEY",
    ))
    .expect("the pattern is valid")
});

static AWS_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(AKIA|ASIA)[0-9A-Z]{16}\b").expect("the pattern is valid"));

static LONG_RUN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z0-9_+/=-]{32,}").expect("the pattern is valid"));

/// Whether the name of a field says that it holds a secret, such as `api_key`.
pub fn is_secret_name(name: &str) -> bool {
    SECRET_NAME.is_match(name)
}

/// Whether a value might hold a credential anywhere inside: under a key with a secret's name, after
/// such a name in a list, or in a text that looks like one.
pub fn may_hold(value: &Value) -> bool {
    match value {
        Value::String(text) => {
            SECRET.is_match(text) || CREDENTIAL.is_match(text) || AWS_KEY.is_match(text) || is_token(text)
        }
        Value::Array(items) => items
            .iter()
            .any(|item| may_hold(item) || item.as_str().is_some_and(is_secret_name)),
        Value::Object(fields) => fields
            .iter()
            .any(|(name, value)| is_secret_name(name) || may_hold(value)),
        _ => false,
    }
}

/// A long run of letters and digits in both cases, as random keys are, unlike names and hex ids.
fn is_token(text: &str) -> bool {
    LONG_RUN.find_iter(text).any(|run| {
        let run = run.as_str();

        run.chars().any(|char| char.is_ascii_uppercase())
            && run.chars().any(|char| char.is_ascii_lowercase())
            && run.chars().any(|char| char.is_ascii_digit())
    })
}

/// The path of the first text that looks like a password, token, or private key.
pub fn find(input: &Value) -> Option<String> {
    match input {
        Value::String(text) => SECRET.is_match(text).then(String::new),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .find_map(|(index, item)| Some(join(&index.to_string(), &find(item)?))),
        Value::Object(fields) => fields.iter().find_map(|(name, value)| Some(join(name, &find(value)?))),
        _ => None,
    }
}

fn join(name: &str, rest: &str) -> String {
    if rest.is_empty() {
        name.to_owned()
    } else {
        format!("{name}.{rest}")
    }
}
