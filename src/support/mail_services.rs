//! The companies that run mail servers for others, and how to recognize them.

use serde::Serialize;

#[derive(Debug, PartialEq, Serialize)]
pub struct MailService {
    pub name: &'static str,
    /// Its mail servers are in these domains, and so are the lists of servers that send its email and
    /// what programs connect to.
    pub domains: &'static [&'static str],
    /// Whether it only passes email on to a mailbox somewhere else.
    pub is_relay: bool,
    /// What providers with its mailboxes are called.
    #[serde(skip)]
    pub keywords: &'static [&'static str],
    /// What an SPF record includes to let it send email.
    #[serde(skip)]
    pub spf: &'static str,
    /// Where its DKIM key is, unless everyone picks a name for it.
    #[serde(skip)]
    pub dkim: Option<&'static str>,
}

pub const MAIL_SERVICES: [MailService; 11] = [
    mailboxes(
        "Google",
        &["google.com", "googlemail.com", "gmail.com", "googlehosted.com"],
        &["google", "gmail"],
        "_spf.google.com",
        Some("google"),
    ),
    mailboxes(
        "Microsoft 365",
        &["outlook.com", "mx.microsoft", "office365.com"],
        &["microsoft", "outlook", "office 365"],
        "spf.protection.outlook.com",
        Some("selector1"),
    ),
    mailboxes(
        "iCloud",
        &["icloud.com", "me.com"],
        &["icloud", "apple"],
        "icloud.com",
        Some("sig1"),
    ),
    mailboxes(
        "Zoho",
        &["zoho.com", "zoho.eu", "zoho.in", "zohomail.com"],
        &["zoho"],
        "zohomail.com",
        None,
    ),
    mailboxes("Titan", &["titan.email"], &["titan"], "spf.titan.email", Some("titan1")),
    mailboxes(
        "Hostinger Email",
        &["hostinger.com"],
        // Hostinger also sells mailboxes at other services...
        &[],
        "_spf.mail.hostinger.com",
        Some("hostingermail-a"),
    ),
    mailboxes(
        "Proton",
        &["protonmail.ch"],
        &["proton"],
        "_spf.protonmail.ch",
        Some("protonmail"),
    ),
    mailboxes(
        "Fastmail",
        &["messagingengine.com", "fastmail.com"],
        &["fastmail"],
        "spf.messagingengine.com",
        Some("fm1"),
    ),
    relay("Cloudflare Email Routing", &["mx.cloudflare.net"]),
    relay("ImprovMX", &["improvmx.com"]),
    relay("SpamExperts", &["antispamcloud.com", "spamexperts.com"]),
];

/// The DKIM key that cPanel creates.
pub const CPANEL_DKIM: &str = "default";

/// The names of the DKIM keys that domains can have, as far as they aren't picked by hand.
pub fn dkim_keys() -> impl Iterator<Item = &'static str> {
    MAIL_SERVICES
        .iter()
        .filter_map(|service| service.dkim)
        .chain([CPANEL_DKIM])
}

const fn mailboxes(
    name: &'static str,
    domains: &'static [&'static str],
    keywords: &'static [&'static str],
    spf: &'static str,
    dkim: Option<&'static str>,
) -> MailService {
    MailService {
        name,
        domains,
        is_relay: false,
        keywords,
        spf,
        dkim,
    }
}

const fn relay(name: &'static str, domains: &'static [&'static str]) -> MailService {
    MailService {
        name,
        domains,
        is_relay: true,
        keywords: &[],
        spf: "",
        dkim: None,
    }
}

impl MailService {
    pub fn owns(&self, host: &str) -> bool {
        self.domains.iter().any(|domain| {
            host.strip_suffix(domain)
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        })
    }

    /// The service that a mail server belongs to.
    pub fn of_host(host: &str) -> Option<&'static Self> {
        MAIL_SERVICES.iter().find(|service| service.owns(host))
    }

    /// The service that names its DKIM keys like this. They often come in pairs, such as `selector1` and
    /// `selector2`.
    pub fn of_key(selector: &str) -> Option<&'static Self> {
        let stem = |key: &str| key.split(['-', '1', '2', '3']).next().map(str::to_owned);

        MAIL_SERVICES
            .iter()
            .find(|service| service.dkim.is_some_and(|key| stem(key) == stem(selector)))
    }

    /// The service whose mailboxes a provider in the inventory stands for.
    pub fn of_provider(name: &str) -> Option<&'static Self> {
        let name = name.to_lowercase();

        MAIL_SERVICES
            .iter()
            .find(|service| service.keywords.iter().any(|keyword| name.contains(keyword)))
    }
}
