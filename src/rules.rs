use std::sync::LazyLock;

use laravel::time::tz::TimeZone;
use laravel::validation::{Field, RuleError, ValidationRule};
use regex::Regex;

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
