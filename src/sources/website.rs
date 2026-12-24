//! Reads what a website gives away about the server and the app behind it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use laravel::http::client::StreamedResponse;
use laravel::prelude::*;
use laravel::stream::StreamExt;
use laravel::task;
use regex::Regex;
use serde::Serialize;

/// Headers that nearly every website has, whatever it's made with.
const COMMON: [&str; 25] = [
    "accept-ch",
    "accept-ranges",
    "age",
    "alt-svc",
    "connection",
    "content-length",
    "content-security-policy",
    "content-security-policy-report-only",
    "critical-ch",
    "date",
    "etag",
    "expires",
    "last-modified",
    "nel",
    "permissions-policy",
    "referrer-policy",
    "report-to",
    "reporting-endpoints",
    "set-cookie",
    "strict-transport-security",
    "transfer-encoding",
    "vary",
    "x-content-type-options",
    "x-frame-options",
    "x-xss-protection",
];

/// How much of a page is read, which is enough for everything that it loads.
const MOST_BYTES: usize = 128 * 1024;
const MOST_CHARACTERS: usize = 200;
const MOST_FILES: usize = 10;

static TITLE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?is)<title[^>]*>(.*?)</title>"));
static GENERATOR: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"(?is)<meta[^>]+name=["']generator["'][^>]+content=["']([^"']+)"#));
static FILE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"(?i)(?:src|href)=["']([^"'?]+\.(?:js|mjs|css))(?:\?[^"']*)?["']"#));

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Page {
    pub status: u16,
    pub response_ms: i32,
    /// Where it was found in the end, after all redirects.
    pub address: String,
    pub headers: BTreeMap<String, String>,
    /// Only their names, because what they hold can be a session.
    pub cookies: BTreeSet<String>,
    pub title: Option<String>,
    /// What the page says that it's made with.
    pub generator: Option<String>,
    pub files: Vec<String>,
}

impl Page {
    pub(super) async fn read(response: StreamedResponse, response_ms: i32) -> Self {
        let headers = response.headers();
        let shown = headers
            .iter()
            .filter(|(name, _)| !COMMON.contains(&name.as_str()))
            .filter_map(|(name, value)| Some((name.to_string(), shorten(value.to_str().ok()?))))
            .collect();
        let cookies = headers
            .get_all("set-cookie")
            .iter()
            .filter_map(|cookie| Some(shorten(cookie.to_str().ok()?.split_once('=')?.0)))
            .collect();
        let mut page = Self {
            status: response.status().as_u16(),
            response_ms,
            address: shorten(response.url()),
            headers: shown,
            cookies,
            title: None,
            generator: None,
            files: Vec::new(),
        };

        page.read_body(&start_of(response).await);

        page
    }

    fn read_body(&mut self, body: &str) {
        let first = |pattern: &Regex| Some(shorten(&pattern.captures(body)?[1]));

        self.title = first(&TITLE);
        self.generator = first(&GENERATOR);

        for file in FILE.captures_iter(body).map(|found| shorten(&found[1])) {
            if self.files.len() < MOST_FILES && !self.files.contains(&file) {
                self.files.push(file);
            }
        }
    }
}

/// Whatever arrives of a page before it gets too large or takes too long.
async fn start_of(response: StreamedResponse) -> String {
    let mut chunks = response.chunks();
    let mut body = Vec::new();

    let _ = task::timeout(10.seconds(), async {
        while body.len() < MOST_BYTES
            && let Some(Ok(chunk)) = chunks.next().await
        {
            body.extend_from_slice(&chunk);
        }
    })
    .await;
    body.truncate(MOST_BYTES);

    String::from_utf8_lossy(&body).into_owned()
}

fn shorten(text: &str) -> String {
    text.trim().chars().take(MOST_CHARACTERS).collect()
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("the pattern is valid")
}
