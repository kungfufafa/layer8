use std::net::{IpAddr, SocketAddr};
use std::sync::LazyLock;

use regex::{Regex, RegexBuilder};
use serde_json::Value;

const NAME: &str = r"(password|passwd|sandi|secret|api[\s_-]?key|token|private[\s_-]?key)";

static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    // With words in between, it's only a secret when it looks like one, and not a place such as "1Password"...
    let sentence = r"\w*(\s+\w+){0,3}\s*[:=]\s*[^\s/]*[a-z][^\s/]*\d";

    Regex::new(&format!(
        r"(?i){NAME}\s*[:=]\s*\S+|{NAME}{sentence}|BEGIN [A-Z ]*PRIVATE KEY"
    ))
    .expect("the pattern is valid")
});

/// What looks like a credential, written the many ways that people note them down. Keeping one out of
/// sight costs little, so this leans to hiding.
static CREDENTIAL: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    // A value with a letter and then a digit, as passwords have and words don't...
    let value = r"[^\s,;/]*[a-z][^\s,;/]*\d";
    let strong = r"(password|passwd|pwd|passphrase|sandi|secret|token|api[_-]?key|access[_-]?key|authorization)";

    [
        r"[a-z][a-z0-9+.-]*://[^\s/:@]+:[^\s/@]+@".to_owned(),
        format!(r"{strong}\w*\s*[:=]\s*\S"),
        format!(r"(password|passwd|passphrase|sandi|secret|token|kunci)\w*(\s+\w+){{0,3}}\s*[:=]?\s*{value}"),
        format!(r"\b(pass|pw|key|auth|wifi|wi-fi|wpa2?)\b(\s+\w+){{0,2}}\s*[:=]?\s*{value}"),
        r"\bpin\b(\s+\w+){0,2}\s*[:=]?\s*\d{4,8}\b".to_owned(),
        r"\b\w*_(secret|password|passwd|token|key)\w*[\s:=]+[^\s,;]{8,}".to_owned(),
        r"\b(login|user|username|akun)\b\s*[:=]?\s*[^\s/]+\s*/\s*[^\s/]+".to_owned(),
        r"\b(mysql|mysqldump|mysqladmin|mariadb|mariadb-dump)\b.*\s-p\s*[^\s-]".to_owned(),
        r"\bsshpass\b.*\s-p\s*\S".to_owned(),
        r"\b(docker|podman|nerdctl|helm)\s+login\b.*\s(-p|--password)[\s=]*[^\s-]".to_owned(),
        r"\bredis-cli\b.*\s(-a|--pass)[\s=]*[^\s-]".to_owned(),
        r#"\bcurl\b.*\s(-u|--user)[\s=]*['"]?[^\s:'"]+:[^\s'"]"#.to_owned(),
        r"(^|\s)--password(=|\s+)[^\s-]".to_owned(),
        r"\bbearer\s+[a-z0-9._~+/=-]{8,}".to_owned(),
        r"\beyJ[a-z0-9_-]{8,}\.[a-z0-9_-]+".to_owned(),
        r"hooks\.slack\.com/services/|/services/T[a-z0-9]+/B[a-z0-9]+/|discord(app)?\.com/api/webhooks/|/bot\d{6,}:[\w-]{20,}".to_owned(),
        r"BEGIN [A-Z ]*PRIVATE KEY".to_owned(),
        concat!(
            r"\b(gh[pousr]_[a-z0-9]{20,}|github_pat_\w{20,}|glpat-[\w-]{20,}|xox[abposr]-[\w-]{10,}",
            r"|sk-(ant-|proj-)?[\w-]{20,}|[sr]k_live_\w{16,}|AIza[\w-]{30,}|npm_\w{30,}|dckr_pat_[\w-]{20,}",
            r"|dop_v1_[a-f0-9]{40,}|SG\.[\w-]{16,}\.[\w-]{16,}|hf_[a-z0-9]{30,})",
        )
        .to_owned(),
    ]
    .iter()
    .map(|pattern| {
        RegexBuilder::new(pattern)
            .case_insensitive(true)
            .build()
            .expect("the pattern is valid")
    })
    .collect()
});

/// A setting named in capitals, such as `DB_PASS hunter2` or `APP_KEY=...`.
static SETTING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b[A-Z][A-Z0-9]*_(PASS|PASSWORD|PASSWD|PWD|SECRET|TOKEN|KEY)\b[\s:=]+\S")
        .expect("the pattern is valid")
});

/// A login written before an address without a scheme, such as `root:hunter2@192.0.2.10`.
static LOGIN_AT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b([\w.-]+):[^\s@/:]+@[\w-]+(\.[\w-]+)+").expect("the pattern is valid"));

/// A public SSH key, which is meant to be handed around.
static PUBLIC_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(ssh-(rsa|dss|ed25519)|ecdsa-sha2-\S+|sk-ssh-\S+)\s+AAAA[A-Za-z0-9+/=]+")
        .expect("the pattern is valid")
});

static AWS_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(AKIA|ASIA)[0-9A-Z]{16}\b").expect("the pattern is valid"));

static LONG_RUN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z0-9_+/=-]{24,}").expect("the pattern is valid"));

/// A hostname with at least one dot, such as `*.example.com` or `_dmarc.example.com`, and maybe a port.
static HOSTNAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(\*\.)?([a-z0-9_]([a-z0-9_-]*[a-z0-9_])?\.)+[a-z0-9]([a-z0-9-]*[a-z0-9])?\.?(:\d{1,5})?$")
        .expect("the pattern is valid")
});

/// Words that make a name a secret's, wherever they stand in it.
const SECRET_WORDS: [&str; 19] = [
    "password",
    "passwd",
    "pass",
    "pwd",
    "pw",
    "passphrase",
    "secret",
    "secrets",
    "token",
    "tokens",
    "credential",
    "credentials",
    "community",
    "sandi",
    "kunci",
    "authorization",
    "apikey",
    "privatekey",
    "pin",
];

/// What turns `key` into a secret's name, as in `api_key`, unlike `public_key` or `key_id`.
const SECRET_KEYS: [&str; 10] = [
    "api",
    "access",
    "private",
    "secret",
    "encryption",
    "ssh",
    "license",
    "master",
    "signing",
    "app",
];

/// Last words of names that are about a secret rather than the secret itself, as in `token_ttl`.
const ABOUT_A_SECRET: [&str; 16] = [
    "ttl", "expiry", "expires", "url", "uri", "id", "type", "name", "count", "length", "hint", "label", "kind", "mode",
    "days", "required",
];

/// The names of fields for hostnames, besides those of addresses.
const HOSTNAMES: [&str; 5] = ["hostname", "host", "match_host", "fqdn", "nameservers"];

/// Whether the name of a field says that it holds a secret, such as `api_key` or `ssh_pass`.
pub fn is_secret_name(name: &str) -> bool {
    let words = words_of(name);

    if words.last().is_some_and(|word| ABOUT_A_SECRET.contains(&word.as_str())) {
        return false;
    }

    words.iter().enumerate().any(|(index, word)| {
        SECRET_WORDS.contains(&word.as_str())
            || (word == "key" && index > 0 && SECRET_KEYS.contains(&words[index - 1].as_str()))
    })
}

/// Whether a value holds only what anyone can look up, which is never hidden: the target of a DNS record,
/// such as the keys that mail servers and site checks publish there, or nothing but hostnames and
/// addresses in a field named for them.
pub fn is_public(field: &str, value: &Value) -> bool {
    field == "target" || (is_named_for_a_place(field) && holds_only_places(value))
}

fn is_named_for_a_place(field: &str) -> bool {
    let name = field.rsplit('.').next().unwrap_or(field);
    let is_an_address = words_of(name)
        .last()
        .is_some_and(|word| matches!(word.as_str(), "address" | "ip" | "ipv4" | "ipv6"));

    HOSTNAMES.contains(&name) || is_an_address
}

fn holds_only_places(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text
            .split([',', ' ', '\t', '\n'])
            .filter(|part| !part.is_empty())
            .all(is_place),
        Value::Array(items) => items.iter().all(holds_only_places),
        _ => false,
    }
}

/// An address, maybe with a port or the length of its prefix, or a hostname.
fn is_place(text: &str) -> bool {
    let address = match text.split_once('/') {
        Some((address, prefix)) if prefix.parse::<u8>().is_ok() => address,
        _ => text,
    };

    address.parse::<IpAddr>().is_ok() || address.parse::<SocketAddr>().is_ok() || HOSTNAME.is_match(text)
}

/// The lowercase words of a name, whether they're split by signs or by capitals as in `privateKey`.
fn words_of(name: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut previous = ' ';

    for char in name.chars() {
        if !char.is_alphanumeric() {
            previous = ' ';
            continue;
        }
        let starts_word = previous == ' ' || (previous.is_lowercase() && char.is_uppercase());
        match words.last_mut() {
            Some(word) if !starts_word => word.extend(char.to_lowercase()),
            _ => words.push(char.to_lowercase().collect()),
        }
        previous = char;
    }

    words
}

/// Whether a value might hold a credential anywhere inside: under a key with a secret's name, after
/// such a name in a list, or in a text that looks like one.
pub fn may_hold(value: &Value) -> bool {
    match value {
        Value::String(text) => holds_credential(text),
        Value::Array(items) => items
            .iter()
            .any(|item| may_hold(item) || item.as_str().is_some_and(is_secret_name)),
        Value::Object(fields) => fields
            .iter()
            .any(|(name, value)| is_secret_name(name) || may_hold(value)),
        _ => false,
    }
}

fn holds_credential(text: &str) -> bool {
    let text = PUBLIC_KEY.replace_all(text, "");

    SECRET.is_match(&text)
        || CREDENTIAL.iter().any(|pattern| pattern.is_match(&text))
        || SETTING.is_match(&text)
        || AWS_KEY.is_match(&text)
        || LOGIN_AT
            .captures_iter(&text)
            .any(|login| !login[1].eq_ignore_ascii_case("mailto"))
        || is_token(&text)
}

/// A long run that switches between small letters, capitals, and digits as often as random keys do,
/// unlike names, paths, and hex ids.
fn is_token(text: &str) -> bool {
    LONG_RUN.find_iter(text).any(|run| {
        let pieces: Vec<&str> = run.as_str().split(['/', '_', '-', '.', '+', '=']).collect();
        let length: usize = pieces.iter().map(|piece| piece.len()).sum();
        let switches: usize = pieces
            .iter()
            .map(|piece| {
                piece
                    .as_bytes()
                    .windows(2)
                    .filter(|pair| {
                        let (a, b) = (pair[0], pair[1]);
                        (a.is_ascii_lowercase() && b.is_ascii_uppercase()) || (a.is_ascii_digit() != b.is_ascii_digit())
                    })
                    .count()
            })
            .sum();
        let has = |kind: fn(&u8) -> bool| run.as_str().as_bytes().iter().any(kind);

        has(u8::is_ascii_uppercase)
            && has(u8::is_ascii_lowercase)
            && has(u8::is_ascii_digit)
            && switches >= 6
            && switches * 4 >= length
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
