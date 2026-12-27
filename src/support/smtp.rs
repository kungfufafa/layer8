//! Sends email through an SMTP server, which the framework leaves to the application.

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use laravel::mail::{Email, SentMessage, Transport};
use laravel::prelude::*;
use laravel::task;
use rustls::ClientConfig;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::ServerName;
use rustls_platform_verifier::BuilderVerifierExt;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::config::services::Smtp;

trait Connection: AsyncRead + AsyncWrite + Unpin + Send {}

impl<T: AsyncRead + AsyncWrite + Unpin + Send> Connection for T {}

/// How the connection to the server is kept private: from the start (often port 465), after
/// asking with STARTTLS (often port 587), or not at all.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Encryption {
    Tls,
    Starttls,
    None,
}

impl Encryption {
    fn named(name: &str) -> Self {
        match name.trim().to_lowercase().as_str() {
            "tls" | "ssl" | "smtps" => Self::Tls,
            "none" | "" => Self::None,
            _ => Self::Starttls,
        }
    }
}

/// A reply that the server gave instead of the one that was expected, whose code tells what kind of refusal it
/// is without repeating what the server said.
#[derive(Debug, thiserror::Error)]
#[error("the SMTP server refused {command}: {reply}")]
pub struct Refusal {
    pub command: String,
    pub code: Option<u16>,
    reply: String,
}

pub struct SmtpTransport {
    pub smtp: Smtp,
}

impl Transport for SmtpTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        let message = email.to_mime().await?;
        let recipients: Vec<&str> = email
            .to()
            .iter()
            .chain(email.cc())
            .chain(email.bcc())
            .map(|address| address.email())
            .collect();

        let delivery = async {
            let mut session = Session::open(&self.smtp).await?;
            session.deliver(email.from().email(), &recipients, &message).await?;
            session.quit().await;

            Ok::<_, laravel::Error>(())
        };
        task::timeout(60.seconds(), delivery)
            .await
            .map_err(|_| failure("the SMTP server took too long to answer"))??;

        Ok(SentMessage::new(email.id()))
    }
}

struct Session {
    stream: BufReader<Box<dyn Connection>>,
    capabilities: Vec<String>,
}

impl Session {
    async fn open(smtp: &Smtp) -> laravel::Result<Self> {
        let encryption = Encryption::named(&smtp.encryption);
        let tcp: Box<dyn Connection> = Box::new(TcpStream::connect((smtp.host.as_str(), smtp.port)).await?);
        let stream = match encryption {
            Encryption::Tls => secure(tcp, &smtp.host).await?,
            Encryption::Starttls | Encryption::None => tcp,
        };
        let mut session = Self {
            stream: BufReader::new(stream),
            capabilities: Vec::new(),
        };

        session.expect("greeting", &[220]).await?;
        session.hello().await?;

        if encryption == Encryption::Starttls {
            session.command("STARTTLS", &[220]).await?;
            let plain = std::mem::replace(&mut session.stream, BufReader::new(Box::new(tokio::io::empty())));
            session.stream = BufReader::new(secure(plain.into_inner(), &smtp.host).await?);
            session.hello().await?;
        }

        if let Some(username) = &smtp.username {
            session
                .log_in(username, smtp.password.as_deref().unwrap_or_default())
                .await?;
        }

        Ok(session)
    }

    async fn hello(&mut self) -> laravel::Result<()> {
        let lines = self.command("EHLO layer8", &[250]).await?;
        self.capabilities = lines.into_iter().skip(1).map(|line| line.to_uppercase()).collect();

        Ok(())
    }

    async fn log_in(&mut self, username: &str, password: &str) -> laravel::Result<()> {
        let offers_plain = self
            .capabilities
            .iter()
            .any(|line| line.starts_with("AUTH") && line.split_whitespace().any(|method| method == "PLAIN"));

        if offers_plain {
            let credentials = BASE64.encode(format!("\0{username}\0{password}"));
            self.send(&format!("AUTH PLAIN {credentials}")).await?;
            self.expect("AUTH PLAIN", &[235]).await?;
        } else {
            self.command("AUTH LOGIN", &[334]).await?;
            self.send(&BASE64.encode(username)).await?;
            self.expect("AUTH LOGIN", &[334]).await?;
            self.send(&BASE64.encode(password)).await?;
            self.expect("AUTH LOGIN", &[235]).await?;
        }

        Ok(())
    }

    async fn deliver(&mut self, from: &str, recipients: &[&str], message: &[u8]) -> laravel::Result<()> {
        self.command(&format!("MAIL FROM:<{from}>"), &[250]).await?;

        for recipient in recipients {
            self.command(&format!("RCPT TO:<{recipient}>"), &[250, 251]).await?;
        }

        self.command("DATA", &[354]).await?;
        self.stream.get_mut().write_all(&dot_stuffed(message)).await?;
        self.stream.get_mut().write_all(b".\r\n").await?;
        self.expect("DATA", &[250]).await?;

        Ok(())
    }

    async fn quit(mut self) {
        self.command("QUIT", &[221]).await.ok();
    }

    async fn command(&mut self, command: &str, expected: &[u16]) -> laravel::Result<Vec<String>> {
        self.send(command).await?;

        let name = command.split_whitespace().next().unwrap_or_default();
        self.expect(name, expected).await
    }

    async fn send(&mut self, line: &str) -> laravel::Result<()> {
        let stream = self.stream.get_mut();
        stream.write_all(format!("{line}\r\n").as_bytes()).await?;
        stream.flush().await?;

        Ok(())
    }

    /// Reads a reply, whose lines all start with its code and a dash, but for the last one.
    async fn expect(&mut self, name: &str, expected: &[u16]) -> laravel::Result<Vec<String>> {
        let mut lines = Vec::new();

        loop {
            let mut line = String::new();
            if self.stream.read_line(&mut line).await? == 0 {
                return Err(failure(&format!("the SMTP server hung up after {name}")));
            }
            let line = line.trim_end().to_owned();
            let is_last = line.as_bytes().get(3) != Some(&b'-');
            let code: Option<u16> = line.get(..3).and_then(|code| code.parse().ok());
            lines.push(line.get(4..).unwrap_or_default().to_owned());

            if is_last {
                return match code {
                    Some(code) if expected.contains(&code) => Ok(lines),
                    _ => Err(laravel::Error::new(
                        500,
                        Refusal {
                            command: name.to_owned(),
                            code,
                            reply: line,
                        },
                    )),
                };
            }
        }
    }
}

async fn secure(stream: Box<dyn Connection>, host: &str) -> laravel::Result<Box<dyn Connection>> {
    let provider = CryptoProvider::get_default()
        .cloned()
        .ok_or_else(|| failure("no TLS crypto provider is installed"))?;
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_platform_verifier()?
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_owned()).map_err(|_| failure("the SMTP host isn't a valid name"))?;

    Ok(Box::new(
        TlsConnector::from(Arc::new(config)).connect(name, stream).await?,
    ))
}

/// The message with CRLF line endings and every line that starts with a dot doubled, ending in a
/// line break, as DATA expects it before the closing dot.
fn dot_stuffed(message: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(message).replace("\r\n", "\n");
    let mut stuffed = String::with_capacity(text.len() + 64);

    for line in text.trim_end_matches('\n').split('\n') {
        if line.starts_with('.') {
            stuffed.push('.');
        }
        stuffed.push_str(line);
        stuffed.push_str("\r\n");
    }

    stuffed.into_bytes()
}

fn failure(message: &str) -> laravel::Error {
    laravel::Error::msg(message.to_owned())
}
