use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

const NAME: &str = r"(password|passwd|sandi|secret|api[\s_-]?key|token|private[\s_-]?key)";

static SECRET_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("(?i){NAME}")).expect("the pattern is valid"));

static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    // With words in between, it's only a secret when it looks like one, and not a place such as "1Password"...
    let sentence = r"\w*(\s+\w+){0,3}\s*[:=]\s*[^\s/]*[a-z][^\s/]*\d";

    Regex::new(&format!(
        r"(?i){NAME}\s*[:=]\s*\S+|{NAME}{sentence}|BEGIN [A-Z ]*PRIVATE KEY"
    ))
    .expect("the pattern is valid")
});

/// Whether the name of a field says that it holds a secret, such as `api_key`.
pub fn is_secret_name(name: &str) -> bool {
    SECRET_NAME.is_match(name)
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
