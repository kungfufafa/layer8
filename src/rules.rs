use std::sync::LazyLock;

use laravel::time::tz::TimeZone;
use laravel::validation::{Field, InputValue, Message, RuleError, ValidationRule};
use regex::Regex;

use crate::actions::keep_files_alike;
use crate::models::BackupDestination;
use crate::support::cidr::Cidr;
use crate::support::{urls, zones};

static HOST_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\A(\*\.)?([a-z0-9_]([a-z0-9_-]{0,61}[a-z0-9_])?\.)+[a-z]([a-z0-9-]{0,61}[a-z0-9])?\z")
        .expect("the pattern is valid")
});

pub fn is_host_name(text: &str) -> bool {
    HOST_NAME.is_match(text)
}

/// Accepts a full hostname, optionally with a wildcard, such as `*.example.com`.
pub struct HostName;

impl ValidationRule for HostName {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match text(field) {
            Some(hostname) if !is_host_name(hostname) => {
                Err(field.reject("Enter a full domain, such as app.example.com."))
            }
            _ => Ok(()),
        }
    }
}

/// Rejects a hostname that isn't part of a domain someone can register, such as `co.id`.
pub struct UnderRegistrableDomain;

impl ValidationRule for UnderRegistrableDomain {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match text(field) {
            Some(hostname) if zones::registrable_domain(hostname).is_none() => {
                Err(field.reject("The :attribute must be part of a registered domain."))
            }
            _ => Ok(()),
        }
    }
}

/// Accepts only a domain that someone can register, such as `example.co.id`.
pub struct RegistrableDomain;

impl ValidationRule for RegistrableDomain {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match text(field) {
            Some(name) if zones::registrable_domain(name) != Some(name) => {
                Err(field.reject("The :attribute must be a registered domain, such as example.co.id."))
            }
            _ => Ok(()),
        }
    }
}

/// Accepts the name of a time zone, such as `Asia/Jakarta`.
pub struct KnownTimezone;

impl ValidationRule for KnownTimezone {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match text(field) {
            Some(name) if TimeZone::get(name).is_err() => Err(field.reject("The :attribute isn't a time zone.")),
            _ => Ok(()),
        }
    }
}

/// Accepts a full path on a server, such as `/srv/app`, without `.` or `..` in it, which tar would read
/// differently than a person.
pub struct ServerPath;

impl ValidationRule for ServerPath {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let is_path = |path: &str| {
            path.starts_with('/') && !path.contains('\0') && path.split('/').all(|part| part != "." && part != "..")
        };

        // The whole disk, or what the kernel makes up as it's read rather than keeps.
        let is_refused = |path: &str| {
            let first = path.split('/').find(|part| !part.is_empty());
            first.is_none_or(|first| ["proc", "sys", "dev"].contains(&first))
        };

        match text(field) {
            Some(path) if !is_path(path) => Err(field.reject("Enter a full path, such as /srv/app, without . or ..")),
            Some(path) if is_refused(path) => {
                Err(field.reject("Enter a path below /, outside /proc, /sys, and /dev, such as /srv/app."))
            }
            _ => Ok(()),
        }
    }
}

/// Accepts a pattern of names that tar leaves out, such as `*.log`, without the one character that no command
/// can carry.
pub struct LeaveOutPattern;

impl ValidationRule for LeaveOutPattern {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match text(field) {
            Some(pattern) if pattern.contains('\0') => {
                Err(field.reject("Enter a pattern such as *.log or /srv/app/cache."))
            }
            _ => Ok(()),
        }
    }
}

/// Accepts the name of a Docker volume, which Docker itself would.
pub struct VolumeName;

impl ValidationRule for VolumeName {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let is_name = |name: &str| {
            let mut characters = name.chars();

            name.len() >= 2
                && characters.next().is_some_and(|first| first.is_ascii_alphanumeric())
                && characters.all(|character| character.is_ascii_alphanumeric() || "_.-".contains(character))
        };

        match text(field) {
            Some(name) if !is_name(name) => Err(field.reject("Enter the name of a Docker volume, such as app_data.")),
            _ => Ok(()),
        }
    }
}

/// Refuses a second storage that keeps its files in the same folder as the first one, which the field it names
/// holds.
pub struct ElsewhereThan(pub &'static str);

impl ValidationRule for ElsewhereThan {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let id = |value: Option<&InputValue>| value.and_then(|value| value.deserialize::<u64>().ok());
        let (Some(first), Some(second)) = (id(field.get(self.0)), id(field.value)) else {
            return Ok(());
        };
        let (Some(first), Some(second)) = (
            BackupDestination::find(first).await?,
            BackupDestination::find(second).await?,
        ) else {
            return Ok(());
        };

        match keep_files_alike(&first, &second).await {
            true => Err(field.reject(
                Message::new(
                    "The second storage keeps its files in the same folder as :first, so it would hold no second copy. Choose a storage at another place.",
                )
                .with("first", first.name),
            )),
            false => Ok(()),
        }
    }
}

pub struct CidrRange;

impl ValidationRule for CidrRange {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match text(field) {
            Some(range) if range.parse::<Cidr>().is_err() => Err(field.reject("Enter a range such as 192.0.2.0/24.")),
            _ => Ok(()),
        }
    }
}

/// Checks that a DNS record's target fits the record's type.
pub struct DnsTarget;

impl ValidationRule for DnsTarget {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let Some(target) = text(field) else { return Ok(()) };
        let record_type = field
            .get("record_type")
            .and_then(|value| value.as_str().map(str::to_uppercase));

        match record_type.as_deref() {
            Some("A") if target.parse::<std::net::Ipv4Addr>().is_err() => {
                Err(field.reject("An A record points at an IPv4 address."))
            }
            Some("AAAA") if target.parse::<std::net::Ipv6Addr>().is_err() => {
                Err(field.reject("An AAAA record points at an IPv6 address."))
            }
            Some("CNAME" | "NS") if !HOST_NAME.is_match(target.trim_end_matches('.')) => {
                Err(field.reject("This record points at a hostname, such as app.example.com."))
            }
            _ => Ok(()),
        }
    }
}

/// Accepts a web address that is still safe to open after it was cleaned.
pub struct WebAddress;

impl ValidationRule for WebAddress {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match text(field) {
            Some(address) if urls::clean(address).is_none() => {
                Err(field.reject("Enter a web address, such as https://example.com."))
            }
            _ => Ok(()),
        }
    }
}

/// Accepts only an `http://` or `https://` link without embedded credentials.
pub struct HttpLink;

impl ValidationRule for HttpLink {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let Some(address) = text(field) else {
            return Ok(());
        };

        match urls::parse_http_link(address) {
            Ok(_) => Ok(()),
            Err(urls::LinkError::HasCredentials) => {
                Err(field.reject("Do not include a username or password in the link."))
            }
            Err(urls::LinkError::Invalid) => {
                Err(field.reject("Enter an address that starts with http:// or https://."))
            }
        }
    }
}

/// Rejects a payment method that holds a card or account number instead of a label.
pub struct NoCardNumber;

impl ValidationRule for NoCardNumber {
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        match text(field) {
            Some(label) if label.chars().filter(char::is_ascii_digit).count() >= 12 => {
                Err(field.reject("Only write a label for the :attribute, not the card or account number."))
            }
            _ => Ok(()),
        }
    }
}

fn text<'a>(field: &Field<'a>) -> Option<&'a str> {
    field.value.and_then(|value| value.as_str())
}
