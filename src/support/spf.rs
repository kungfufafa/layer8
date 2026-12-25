//! The record that lists which servers may send email for a domain.

use std::net::{Ipv4Addr, Ipv6Addr};

/// What one term of a list says.
#[derive(Clone, Debug, PartialEq)]
pub enum SpfTerm {
    /// Takes over the list of another domain, or `None` when which one depends on who sends the email.
    Include(Option<String>),
    /// Allows servers that have to be looked up, such as those behind the domain itself.
    Lookup,
    /// Allows servers by their address.
    Address,
    /// Says what to do with all other servers.
    All,
    /// A setting, which receivers skip when they don't know it.
    Setting,
    Invalid,
}

impl SpfTerm {
    pub fn parse(term: &str) -> Self {
        let lower = term.to_lowercase();
        let mechanism = lower.strip_prefix(['+', '-', '~', '?']).unwrap_or(&lower);
        let (name, value) = mechanism.split_at(mechanism.find([':', '/', '=']).unwrap_or(mechanism.len()));
        let has_value = value.len() > 1;

        match name {
            "include" if has_value && value.starts_with(':') => Self::Include(domain_in(value)),
            "redirect" if has_value && value.starts_with('=') => Self::Include(domain_in(value)),
            "a" | "mx" | "ptr" if value.is_empty() || has_value => Self::Lookup,
            "exists" if has_value => Self::Lookup,
            "ip4" if is_range::<Ipv4Addr>(value) => Self::Address,
            "ip6" if is_range::<Ipv6Addr>(value) => Self::Address,
            "all" if value.is_empty() => Self::All,
            "include" | "redirect" | "a" | "mx" | "ptr" | "exists" | "ip4" | "ip6" | "all" => Self::Invalid,
            _ if value.starts_with('=') && mechanism.len() == lower.len() => Self::Setting,
            _ => Self::Invalid,
        }
    }

    pub fn takes_lookup(&self) -> bool {
        matches!(self, Self::Include(_) | Self::Lookup)
    }

    pub fn includes(&self) -> Option<&str> {
        match self {
            Self::Include(domain) => domain.as_deref(),
            _ => None,
        }
    }
}

pub fn is_spf(text: &str) -> bool {
    has_version(text, "v=spf1")
}

/// The terms of a list, without the version that it starts with.
pub fn terms(text: &str) -> impl Iterator<Item = &str> {
    text.split_whitespace().skip(1)
}

/// Splits what was pasted right behind the end of a list from it, such as the proof in `~allMS=ms123`.
pub fn split_end(term: &str) -> Option<(&str, &str)> {
    let start = term.len() - term.trim_start_matches(['+', '-', '~', '?']).len();
    let end = start + "all".len();
    let (all, rest) = (term.get(..end)?, term.get(end..)?);

    (all[start..].eq_ignore_ascii_case("all") && !rest.is_empty()).then_some((all, rest))
}

pub fn has_version(text: &str, version: &str) -> bool {
    let text = text.trim_start().to_lowercase();

    text.strip_prefix(version)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', ';']))
}

fn domain_in(value: &str) -> Option<String> {
    let domain = value[1..].trim_end_matches('.');

    (!domain.contains('%')).then(|| domain.to_owned())
}

/// Whether this is an address such as `:192.0.2.1`, or a range such as `:192.0.2.0/24`.
fn is_range<T: std::str::FromStr>(value: &str) -> bool {
    let Some(value) = value.strip_prefix(':') else {
        return false;
    };
    let (address, length) = value.split_once('/').unwrap_or((value, "0"));

    address.parse::<T>().is_ok() && length.parse::<u8>().is_ok()
}
