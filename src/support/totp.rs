//! Time-based one-time passwords (RFC 6238), as authenticator apps make them: HMAC-SHA1, six
//! digits, and a new code every 30 seconds.

use std::ops::RangeInclusive;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use hmac::{Hmac, KeyInit, Mac};
use qrcode::QrCode;
use qrcode::render::svg;
use sha1::Sha1;

const STEP_SECONDS: i64 = 30;

/// A new secret of 160 bits, as RFC 4226 recommends, in the form that Layer8 stores it.
pub fn new_secret() -> laravel::Result<String> {
    let mut secret = [0_u8; 20];
    getrandom::fill(&mut secret).map_err(|error| laravel::Error::msg(error.to_string()))?;

    Ok(BASE64.encode(secret))
}

/// The value that RFC 4226 truncates the HMAC of a counter to, before it's cut to the digits.
pub fn hotp(secret: &[u8], counter: u64) -> u32 {
    let mut mac = Hmac::<Sha1>::new_from_slice(secret).expect("HMAC takes a key of any length");
    mac.update(&counter.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let offset = usize::from(hash[hash.len() - 1] & 0x0f);
    let bytes = [hash[offset], hash[offset + 1], hash[offset + 2], hash[offset + 3]];

    u32::from_be_bytes(bytes) & 0x7fff_ffff
}

/// The code of a stored secret at one step.
pub fn code(secret: &str, step: u64) -> laravel::Result<String> {
    let secret = BASE64
        .decode(secret)
        .map_err(|error| laravel::Error::msg(error.to_string()))?;

    Ok(format!("{:06}", hotp(&secret, step) % 1_000_000))
}

/// The steps whose codes are accepted now: the current one, and one on either side for a clock that
/// is a little off.
pub fn steps_now() -> RangeInclusive<u64> {
    let step = u64::try_from(laravel::now().timestamp().as_second() / STEP_SECONDS).unwrap_or_default();

    step.saturating_sub(1)..=step + 1
}

/// The secret as authenticator apps take it when it's typed in.
pub fn readable(secret: &str) -> laravel::Result<String> {
    let secret = BASE64
        .decode(secret)
        .map_err(|error| laravel::Error::msg(error.to_string()))?;

    Ok(base32(&secret))
}

/// The link that an authenticator app reads from the QR code.
pub fn link(issuer: &str, account: &str, secret: &str) -> laravel::Result<String> {
    let mut link = url::Url::parse("otpauth://totp")?;
    link.path_segments_mut()
        .map_err(|()| laravel::Error::msg("otpauth links have a path"))?
        .push(&format!("{issuer}:{account}"));
    link.query_pairs_mut()
        .append_pair("secret", &readable(secret)?)
        .append_pair("issuer", issuer)
        .append_pair("algorithm", "SHA1")
        .append_pair("digits", "6")
        .append_pair("period", "30");

    Ok(link.into())
}

/// The QR code of a link as an image to show in a page. It's drawn here, so that the secret in it
/// never leaves Layer8.
pub fn qr_code(link: &str) -> laravel::Result<String> {
    let code = QrCode::new(link.as_bytes()).map_err(|error| laravel::Error::msg(error.to_string()))?;
    let image = code
        .render::<svg::Color<'_>>()
        .min_dimensions(200, 200)
        .quiet_zone(true)
        .build();

    Ok(format!("data:image/svg+xml;base64,{}", BASE64.encode(image)))
}

/// RFC 4648 base32 without padding, which authenticator apps expect.
fn base32(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut text = String::new();

    for chunk in bytes.chunks(5) {
        let mut buffer = [0_u8; 5];
        buffer[..chunk.len()].copy_from_slice(chunk);
        let bits = buffer.iter().fold(0_u64, |bits, byte| (bits << 8) | u64::from(*byte));
        let characters = (chunk.len() * 8).div_ceil(5);

        for index in 0..characters {
            let value = (bits >> (35 - index * 5)) & 0x1f;
            text.push(char::from(ALPHABET[usize::try_from(value).unwrap_or_default()]));
        }
    }

    text
}
