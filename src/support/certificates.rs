use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use laravel::http::client::reqwest::ClientBuilder;
use laravel::time::Timestamp;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, Error, SignatureScheme};
use rustls_platform_verifier::Verifier;
use sha2::{Digest, Sha256};
use x509_cert::Certificate;
use x509_cert::der::Decode;
use x509_cert::time::Time;

/// Trusts what this computer trusts, and one certificate that someone compared by hand. Nothing is
/// sent to a server whose certificate was refused.
#[derive(Clone, Debug)]
pub struct Trust {
    fingerprint: Option<String>,
    refused: Arc<Mutex<Option<String>>>,
    /// The certificate of every server that was asked, by its name.
    shown: Arc<Mutex<HashMap<String, ShownCertificate>>>,
}

/// A certificate that a server showed, whether it was trusted or not.
#[derive(Clone, Debug)]
pub struct ShownCertificate {
    pub issuer: String,
    pub issued_at: Timestamp,
    pub expires_at: Timestamp,
}

#[derive(Debug)]
struct TrustVerifier {
    trust: Trust,
    authorities: Verifier,
}

impl Trust {
    pub fn new(fingerprint: Option<String>) -> Self {
        Self {
            fingerprint,
            refused: Arc::default(),
            shown: Arc::default(),
        }
    }

    /// The fingerprint of the latest certificate that was refused.
    pub fn refused(&self) -> Option<String> {
        self.refused.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn certificate(&self, host: &str) -> Option<ShownCertificate> {
        let shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);

        shown.get(&host.to_lowercase()).cloned()
    }

    pub fn configure(&self, transport: ClientBuilder) -> ClientBuilder {
        match self.tls() {
            Ok(tls) => transport.tls_backend_preconfigured(tls),
            Err(error) => {
                tracing::error!(%error, "the certificates of this computer couldn't be read");
                transport
            }
        }
    }

    fn tls(&self) -> Result<ClientConfig, Error> {
        let provider = CryptoProvider::get_default()
            .cloned()
            .ok_or_else(|| Error::General("no crypto provider is installed".to_owned()))?;
        let verifier = TrustVerifier {
            trust: self.clone(),
            authorities: Verifier::new(Arc::clone(&provider))?,
        };

        Ok(ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth())
    }
}

impl ServerCertVerifier for TrustVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let fingerprint = fingerprint(end_entity);

        if let Some(certificate) = ShownCertificate::read(end_entity) {
            let mut shown = self.trust.shown.lock().unwrap_or_else(PoisonError::into_inner);
            shown.insert(server_name.to_str().to_lowercase(), certificate);
        }

        if self.trust.fingerprint.as_ref() == Some(&fingerprint) {
            return Ok(ServerCertVerified::assertion());
        }

        self.authorities
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
            .inspect_err(|_| {
                *self.trust.refused.lock().unwrap_or_else(PoisonError::into_inner) = Some(fingerprint);
            })
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.authorities.verify_tls12_signature(message, certificate, signature)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        self.authorities.verify_tls13_signature(message, certificate, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.authorities.supported_verify_schemes()
    }
}

impl ShownCertificate {
    fn read(certificate: &CertificateDer<'_>) -> Option<Self> {
        let certificate = Certificate::from_der(certificate).ok()?;
        let tbs = certificate.tbs_certificate();
        let validity = tbs.validity();
        let time = |time: Time| Timestamp::from_second(i64::try_from(time.to_unix_duration().as_secs()).ok()?).ok();

        Some(Self {
            issuer: tbs.issuer().to_string(),
            issued_at: time(validity.not_before)?,
            expires_at: time(validity.not_after)?,
        })
    }
}

/// Writes a fingerprint the way that control panels show it, such as `AB:CD:...`.
fn fingerprint(certificate: &CertificateDer<'_>) -> String {
    let digest = Sha256::digest(certificate);
    let bytes: Vec<_> = digest.iter().map(|byte| format!("{byte:02X}")).collect();

    bytes.join(":")
}
