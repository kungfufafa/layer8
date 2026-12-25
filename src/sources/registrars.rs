//! Companies that domains are registered at, which also host the DNS of those that aren't moved elsewhere.

pub(super) mod godaddy;
pub(super) mod namecheap;
pub(super) mod porkbun;

/// How many domains are read at a time, because registrars allow few requests per minute.
const CONCURRENCY: usize = 2;

fn is_served_by(nameservers: &[String], ending: &str) -> bool {
    nameservers.iter().any(|nameserver| nameserver.ends_with(ending))
}
