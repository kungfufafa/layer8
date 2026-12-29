use std::sync::LazyLock;

use laravel::lang;
use laravel::model::model;
use laravel::prelude::*;
use laravel::time::{Timestamp, ZonedDateTime};
use regex::{Captures, Regex};
use serde::{Deserialize, Serialize};

/// How many names a message lists, because Telegram refuses long ones.
const LISTED: usize = 30;

static VARIABLES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{([a-z]+)\}").expect("the pattern is valid"));
static GAPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n[ \t]*\n(?:[ \t]*\n)+").expect("the pattern is valid"));

/// Something that people are told about, in the words of each channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alert {
    pub kind: AlertKind,
    /// What it's about, such as a subdomain, or a server with everything on it.
    pub name: String,
    pub reason: String,
    /// Everything that it's about, of which a message lists only several.
    pub items: Vec<AlertItem>,
    pub place: Option<String>,
    pub since: Option<Timestamp>,
    pub until: Option<Timestamp>,
    /// The page where it's solved.
    pub link: String,
}

/// One of the things that an alert is about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AlertItem {
    /// Such as `subdomain:3` or `backup_destination:2`, as the alerts remember it by.
    pub subject: String,
    pub name: String,
    #[serde(default)]
    pub detail: String,
    /// The clients that it's for, by name.
    #[serde(default)]
    pub clients: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runbook_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incident_url: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    Down,
    Up,
    Certificate,
    /// Something else that is wrong until someone solves it, such as a failed backup.
    Problem,
}

/// Something wrong that the channels were told about, for as long as it lasts.
#[model]
pub struct Announcement {
    pub id: u64,
    /// Such as `hop:3`, or `subscription:5:2027-01-03` with the date that it expires on.
    pub subject: String,
    pub stage: String,
}

impl Alert {
    /// What "send a test" sends, which says that it's a test and names nothing that a receiver could act on.
    pub fn test() -> Self {
        Self {
            kind: AlertKind::Problem,
            name: lang::get!("Test from Layer8"),
            reason: lang::get!("This is only a test."),
            items: Vec::new(),
            place: None,
            since: None,
            until: None,
            link: "/monitors".to_owned(),
        }
    }

    /// What happens when a server with two sites goes down and comes back, or two subscriptions expire, to
    /// try a message out with.
    pub fn example(kind: AlertKind) -> Self {
        if kind == AlertKind::Problem {
            return Self {
                kind,
                name: lang::get!(":count subscriptions expire soon", count = 2),
                reason: String::new(),
                items: vec![
                    AlertItem::new(
                        "subscription:1",
                        "example.com",
                        lang::get!(
                            "Its subscription expires on :time, :days days from now.",
                            time = "31/12/2026",
                            days = 7
                        ),
                    ),
                    AlertItem::new(
                        "subscription:2",
                        "server-1",
                        lang::get!("Its subscription expired on :time.", time = "20/12/2026"),
                    ),
                ],
                place: None,
                since: None,
                until: None,
                link: "/renewals".to_owned(),
            };
        }

        let now = laravel::now().timestamp();
        let is_certificate = kind == AlertKind::Certificate;

        Self {
            kind,
            name: if is_certificate {
                "app.example.com".to_owned()
            } else {
                lang::get!(":place, with everything on it (:count)", place = "server-1", count = 2)
            },
            reason: if is_certificate {
                lang::get!(
                    "Expires on :time, :days days from now.",
                    time = "31/12/2026 07.00",
                    days = 7
                )
            } else {
                lang::get!("It took too long to answer.")
            },
            items: if is_certificate {
                vec![AlertItem::new("subdomain:1", "app.example.com", "")]
            } else {
                vec![
                    AlertItem::new("subdomain:1", "app.example.com", ""),
                    AlertItem::new("subdomain:2", "www.example.com", ""),
                ]
            },
            place: Some("server-1".to_owned()),
            since: (!is_certificate).then(|| now - 12.minutes()),
            until: (kind == AlertKind::Up).then_some(now),
            link: "/monitors".to_owned(),
        }
    }

    /// Fills in a message, with escaped values if it's sent as HTML.
    pub fn text(&self, template: &str, timezone: &str, is_html: bool) -> laravel::Result<String> {
        let since = match self.since {
            Some(since) => format_time(&since.in_tz(timezone)?),
            None => String::new(),
        };
        let link = laravel::url::to(&self.link);
        let runbooks = self.runbooks();
        let incidents = self.incidents();
        let mut text = VARIABLES
            .replace_all(template, |found: &Captures| {
                let value = match &found[1] {
                    "nama" => self.name.clone(),
                    "alasan" => self.reason.clone(),
                    "daftar" => self.list(),
                    "server" => self.place.clone().unwrap_or_default(),
                    "jam" => since.clone(),
                    "lama" => self.duration(),
                    "link" => link.to_string(),
                    "runbook" => runbooks.clone(),
                    "insiden" => incidents.clone(),
                    _ => return found[0].to_owned(),
                };

                if is_html { escape(&value) } else { value }
            })
            .into_owned();

        let mut extra = Vec::new();
        if !template.contains("{runbook}") && !runbooks.is_empty() {
            extra.push(labeled_links(&lang::get!("Runbook"), &runbooks));
        }
        if !template.contains("{insiden}") && !incidents.is_empty() {
            extra.push(labeled_links(&lang::get!("Incident"), &incidents));
        }
        if !extra.is_empty() {
            let block = extra.join("\n");
            let block = if is_html { escape(&block) } else { block };
            text.push_str("\n\n");
            text.push_str(&block);
        }

        Ok(GAPS.replace_all(text.trim(), "\n\n").into_owned())
    }

    pub fn runbooks(&self) -> String {
        collect_links(&self.items, |item| item.runbook_url.as_deref())
    }

    pub fn incidents(&self) -> String {
        collect_links(&self.items, |item| item.incident_url.as_deref())
    }

    pub fn operational_links_text(&self) -> String {
        let mut lines = Vec::new();
        let runbooks = self.runbooks();
        let incidents = self.incidents();

        if !runbooks.is_empty() {
            lines.push(labeled_links(&lang::get!("Runbook"), &runbooks));
        }
        if !incidents.is_empty() {
            lines.push(labeled_links(&lang::get!("Incident"), &incidents));
        }

        lines.join("\n")
    }

    /// The items one per line when there are several, because one of them is what the name and the reason say.
    pub fn list(&self) -> String {
        if self.items.len() < 2 {
            return String::new();
        }

        let mut lines: Vec<String> = self
            .items
            .iter()
            .take(LISTED)
            .map(|item| format!("• {}", item.line()))
            .collect();

        if self.items.len() > LISTED {
            lines.push(lang::get!("and :count more", count = self.items.len() - LISTED));
        }

        lines.join("\n")
    }

    pub fn duration(&self) -> String {
        match (self.since, self.until) {
            (Some(since), Some(until)) => describe_duration(until.duration_since(since).as_secs() / 60),
            _ => String::new(),
        }
    }
}

impl AlertItem {
    pub fn new(subject: impl Into<String>, name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            subject: subject.into(),
            name: name.into(),
            detail: detail.into(),
            clients: Vec::new(),
            runbook_url: None,
            incident_url: None,
        }
    }

    /// Its name, with what is wrong with it when that differs from item to item.
    pub fn line(&self) -> String {
        match self.detail.is_empty() {
            true => self.name.clone(),
            false => format!("{}: {}", self.name, self.detail),
        }
    }
}

pub fn format_time(time: &ZonedDateTime) -> String {
    time.strftime("%d/%m/%Y %H.%M").to_string()
}

/// Writes a duration with its two largest units, such as "2 hours 5 minutes".
fn describe_duration(minutes: i64) -> String {
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, (minutes % 60).max(0));
    let parts = [
        (days, lang::choice!(days, ":count day", ":count days")),
        (hours, lang::choice!(hours, ":count hour", ":count hours")),
        (minutes, lang::choice!(minutes, ":count minute", ":count minutes")),
    ];
    let parts: Vec<String> = parts
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(_, text)| text)
        .take(2)
        .collect();

    if parts.is_empty() {
        lang::get!("less than a minute")
    } else {
        parts.join(" ")
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn collect_links(items: &[AlertItem], pick: impl Fn(&AlertItem) -> Option<&str>) -> String {
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    for item in items {
        let Some(url) = pick(item).map(str::trim).filter(|url| !url.is_empty()) else {
            continue;
        };
        if !pairs
            .iter()
            .any(|(name, existing)| *name == item.name && *existing == url)
        {
            pairs.push((&item.name, url));
        }
    }

    let mut unique: Vec<&str> = Vec::new();
    for &(_, url) in &pairs {
        if !unique.contains(&url) {
            unique.push(url);
        }
    }

    match unique.as_slice() {
        [] => String::new(),
        [only] => (*only).to_owned(),
        _ => pairs
            .into_iter()
            .take(LISTED)
            .map(|(name, url)| format!("• {name}: {url}"))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

fn labeled_links(label: &str, links: &str) -> String {
    if links.contains('\n') {
        format!("{label}:\n{links}")
    } else {
        format!("{label}: {links}")
    }
}
