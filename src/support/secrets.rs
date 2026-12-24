use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    let name = r"(password|passwd|sandi|secret|api[\s_-]?key|token|private[\s_-]?key)";
    // With words in between, it's only a secret when it looks like one, and not a place such as "1Password"...
    let sentence = r"\w*(\s+\w+){0,3}\s*[:=]\s*[^\s/]*[a-z][^\s/]*\d";

    Regex::new(&format!(
        r"(?i){name}\s*[:=]\s*\S+|{name}{sentence}|BEGIN [A-Z ]*PRIVATE KEY"
    ))
    .expect("the pattern is valid")
});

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
