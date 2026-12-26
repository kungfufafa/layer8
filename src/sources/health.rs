//! Finds out whether something answers, the way that a visitor would.

use std::collections::BTreeSet;
use std::error::Error as StdError;
use std::io::{self, ErrorKind};
use std::net::SocketAddr;
use std::time::Instant;

use laravel::container::singleton;
use laravel::http::client::{Client, Error, StreamedResponse};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::{lang, task};
use rustls::CertificateError;
use tokio::net::{TcpStream, lookup_host};
use url::Url;

use crate::models::SyncFailure;
use crate::sources::databases::check_script;
use crate::sources::{ObservedStore, Page, Place, is_public};
use crate::support::certificates::{ShownCertificate, Trust};
use crate::support::ssh::{self, Login};

/// Tiny pages that only fail to load when this computer has no internet.
const REFERENCES: [&str; 2] = [
    "https://cp.cloudflare.com/generate_204",
    "https://www.gstatic.com/generate_204",
];

/// What it takes to check something.
#[derive(Clone, Debug)]
pub enum Probe {
    Site(String),
    /// A hostname, which is only fine without HTTPS if it never had that.
    Host {
        name: String,
        is_secure: bool,
    },
    /// A host and port that should accept connections.
    Port(String),
    Database(Box<Login>, Place),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Finding {
    Answered(Answer),
    /// It didn't answer, for this reason.
    Silent(String),
    /// Layer8 couldn't look, which says nothing about how it does.
    Unclear,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// The status of a site.
    pub status: Option<u16>,
    pub response_ms: i32,
}

/// Checks things once, with new connections.
pub struct Prober {
    client: Client,
    trust: Trust,
    private_key: Option<String>,
}

impl Prober {
    /// Databases can only be checked with the key that their servers let Layer8 in with.
    pub fn new(private_key: Option<String>) -> Self {
        let trust = Trust::new(None);
        let tls = trust.clone();

        Self {
            client: Client::new()
                .timeout(15.seconds())
                .connect_timeout(10.seconds())
                .user_agent("Layer8")
                .configure_transport(move |transport| tls.configure(transport)),
            trust,
            private_key,
        }
    }

    pub async fn check(&self, probe: &Probe) -> Finding {
        match probe {
            Probe::Site(url) => self.check_site(url).await,
            Probe::Host { name, is_secure } => {
                let finding = self.check_site(&format!("https://{name}")).await;
                let is_secure = *is_secure || self.trust.certificate(name).is_some();

                if is_secure || matches!(finding, Finding::Answered(_)) {
                    return finding;
                }

                match self.check_site(&format!("http://{name}")).await {
                    Finding::Answered(answer) => Finding::Answered(answer),
                    _ => finding,
                }
            }
            Probe::Port(address) => check_port(address).await,
            Probe::Database(login, place) => self.check_database(login, place).await,
        }
    }

    /// When the certificate expires that a site showed during a check.
    pub fn certificate_expiry(&self, probe: &Probe) -> Option<Timestamp> {
        match probe {
            Probe::Site(url) => self.expiry_at(url),
            Probe::Host { name, .. } => Some(self.certificate(name)?.expires_at),
            Probe::Port(_) | Probe::Database(..) => None,
        }
    }

    /// The certificate that a host showed during a check.
    pub fn certificate(&self, host: &str) -> Option<ShownCertificate> {
        self.trust.certificate(host)
    }

    /// Whether this computer has internet, without which everything seems to be down.
    pub async fn is_online(&self) -> bool {
        for url in REFERENCES {
            if self.client.get(url).await.is_ok() {
                return true;
            }
        }

        false
    }

    /// Looks at the website of a host, or says why it doesn't open.
    pub async fn open(&self, host: &str) -> Result<Page, String> {
        let mut opened = self.request(&format!("https://{host}")).await;

        if opened.is_err()
            && self.certificate(host).is_none()
            && let Ok(plain) = self.request(&format!("http://{host}")).await
        {
            opened = Ok(plain);
        }

        let (response, response_ms) = opened?;

        Ok(Page::read(response, response_ms).await)
    }

    async fn check_site(&self, url: &str) -> Finding {
        match self.request(url).await {
            Ok((response, response_ms)) => Finding::Answered(Answer {
                status: Some(response.status().as_u16()),
                response_ms,
            }),
            Err(reason) => Finding::Silent(reason),
        }
    }

    /// Returns an answer with how long it took, but without its page, which could be large.
    async fn request(&self, url: &str) -> Result<(StreamedResponse, i32), String> {
        let started = Instant::now();

        match self.client.get(url).stream().await {
            Ok(response) => Ok((response, elapsed_ms(started))),
            Err(_) if self.has_expired(url) => Err(lang::get!("Its SSL certificate has expired.")),
            Err(error) => Err(explain(&error)),
        }
    }

    /// Whether that's what is wrong, which not every computer says when it refuses a certificate.
    fn has_expired(&self, url: &str) -> bool {
        self.expiry_at(url)
            .is_some_and(|expiry| expiry <= laravel::now().timestamp())
    }

    fn expiry_at(&self, url: &str) -> Option<Timestamp> {
        Some(self.trust.certificate(Url::parse(url).ok()?.host_str()?)?.expires_at)
    }

    async fn check_database(&self, login: &Login, place: &Place) -> Finding {
        let Some(private_key) = &self.private_key else {
            return Finding::Unclear;
        };
        let started = Instant::now();

        match ssh::run(login, private_key, &check_script(place)).await {
            Ok(output) if output.text.trim() == "up" => Finding::Answered(Answer {
                status: None,
                response_ms: elapsed_ms(started),
            }),
            Ok(_) => Finding::Silent(lang::get!("The database doesn't accept connections.")),
            Err(SyncFailure::Unreachable) => Finding::Silent(lang::get!("Its server couldn't be reached.")),
            Err(_) => Finding::Unclear,
        }
    }
}

async fn check_port(address: &str) -> Finding {
    let started = Instant::now();

    match task::timeout(10.seconds(), TcpStream::connect(address)).await {
        Ok(Ok(_)) => Finding::Answered(Answer {
            status: None,
            response_ms: elapsed_ms(started),
        }),
        Ok(Err(error)) => Finding::Silent(explain(&error)),
        Err(_) => Finding::Silent(lang::get!("It took too long to answer.")),
    }
}

/// Tries whether a port lets anyone in. Tests swap it for one that knows the answers.
#[derive(Default)]
pub struct PortCheck {
    open: Option<Vec<String>>,
}

#[singleton]
async fn port_check() -> laravel::Result<PortCheck> {
    Ok(PortCheck::default())
}

impl PortCheck {
    /// Only finds these open, such as `192.0.2.10:5432`.
    pub fn fake<const COUNT: usize>(open: [&str; COUNT]) -> Self {
        Self {
            open: Some(open.map(str::to_owned).to_vec()),
        }
    }

    async fn is_open(&self, address: &str, port: u16) -> bool {
        if let Some(open) = &self.open {
            return open.iter().any(|known| *known == format!("{address}:{port}"));
        }

        let connected = async {
            let found: Vec<SocketAddr> = lookup_host((address, port)).await?.collect();
            let is_outside = found.iter().all(|address| is_public(&address.ip().to_string()));

            // Whoever gets in over the private network says nothing about the internet...
            Ok::<_, io::Error>(is_outside && TcpStream::connect(&found[..]).await.is_ok())
        };

        matches!(task::timeout(3.seconds(), connected).await, Ok(Ok(true)))
    }
}

/// Only keeps the open ports of data stores that Layer8 gets in at itself. Neither a server nor its panel
/// knows about a router or a firewall of the provider in front of it.
pub(super) async fn keep_open_ports(stores: &mut [ObservedStore], addresses: &[String]) {
    let ports: BTreeSet<u16> = stores.iter().filter_map(|store| store.open_port).collect();
    let tries: Vec<_> = ports
        .into_iter()
        .flat_map(|port| addresses.iter().map(move |address| (address, port)))
        .collect();
    let answers = task::map(tries, 16, async |(address, port)| -> laravel::Result<_> {
        let check = laravel::resolve::<PortCheck>().await?;

        Ok(check.is_open(address, port).await.then_some(port))
    })
    .await
    .unwrap_or_default();

    for store in stores {
        store.open_port = store.open_port.filter(|port| answers.contains(&Some(*port)));
    }
}

/// Says what an answer means that a site shouldn't give.
pub fn explain_status(status: u16) -> String {
    match status {
        404 => lang::get!("The page is gone (404)."),
        502..=504 => lang::get!("The app behind it doesn't answer (:status).", status = status),
        525 | 526 => lang::get!(
            "Cloudflare doesn't trust the SSL certificate of the server behind it (:status).",
            status = status
        ),
        520..=530 => lang::get!(
            "The server behind Cloudflare doesn't answer (:status).",
            status = status
        ),
        _ => lang::get!("It answers with an error (:status).", status = status),
    }
}

fn explain(error: &(dyn StdError + 'static)) -> String {
    if error.downcast_ref::<Error>().is_some_and(Error::is_timeout) {
        return lang::get!("It took too long to answer.");
    }

    let mut source = Some(error);

    while let Some(cause) = source {
        if let Some(error) = cause.downcast_ref::<rustls::Error>() {
            return match error {
                rustls::Error::InvalidCertificate(
                    CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
                ) => lang::get!("Its SSL certificate is for another address."),
                rustls::Error::InvalidCertificate(_) => lang::get!("Its SSL certificate isn't valid."),
                _ => lang::get!("It couldn't set up a secure connection."),
            };
        }

        if let Some(error) = cause.downcast_ref::<std::io::Error>() {
            match error.kind() {
                ErrorKind::ConnectionRefused => return lang::get!("The connection was refused."),
                ErrorKind::ConnectionReset => return lang::get!("The connection was cut off."),
                ErrorKind::TimedOut => return lang::get!("It took too long to answer."),
                _ => {}
            }

            // What an I/O error wraps isn't its source...
            if let Some(inner) = error.get_ref() {
                source = Some(inner);
                continue;
            }
        }

        let message = cause.to_string();

        // Neither has a type of its own...
        if message.starts_with("dns error") || message.starts_with("failed to lookup address") {
            return lang::get!("Its address couldn't be found in DNS.");
        }

        if message.starts_with("too many redirects") {
            return lang::get!("It keeps redirecting.");
        }

        source = cause.source();
    }

    lang::get!("It couldn't be reached.")
}

fn elapsed_ms(started: Instant) -> i32 {
    i32::try_from(started.elapsed().as_millis()).unwrap_or(i32::MAX)
}
