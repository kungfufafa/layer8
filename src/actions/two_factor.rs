use laravel::model::update;
use laravel::time::Timestamp;
use laravel::validation::invalid;
use laravel::{crypt, lang};
use sha2::{Digest, Sha256};

use crate::models::User;
use crate::support::totp;

const RECOVERY_CODES: usize = 8;

/// Gives someone a new secret for their authenticator app. Two-factor login isn't on until they
/// type a code that it makes.
pub async fn start_two_factor(user: &User) -> laravel::Result<()> {
    if user.has_two_factor() {
        invalid!(code => lang::get!("Two-factor login is on already."));
    }

    let mut user = user.clone();
    update!(user {
        two_factor_secret: Some(crypt::encrypt_string(&totp::new_secret()?)?),
        two_factor_confirmed_at: None::<Timestamp>,
        two_factor_recovery_codes: None::<String>,
        two_factor_used_step: None::<u64>,
    })
    .await?;

    Ok(())
}

/// Turns two-factor login on once someone typed a code from their new secret, and returns the
/// recovery codes to show them once.
pub async fn confirm_two_factor(user: &User, code: &str) -> laravel::Result<Vec<String>> {
    if user.has_two_factor() || user.two_factor_secret.is_none() {
        invalid!(code => lang::get!("Start again, to get a new QR code."));
    }
    if !pass_code(user, code).await? {
        invalid!(code => lang::get!("This code isn't right."));
    }

    let (codes, hashes) = new_recovery_codes()?;
    let mut user = user.clone();
    update!(user {
        two_factor_confirmed_at: Some(laravel::now()),
        two_factor_recovery_codes: Some(hashes),
    })
    .await?;

    Ok(codes)
}

/// Lets someone log in with their password alone again.
pub async fn turn_off_two_factor(user: &User) -> laravel::Result<()> {
    let mut user = user.clone();
    update!(user {
        two_factor_secret: None::<String>,
        two_factor_confirmed_at: None::<Timestamp>,
        two_factor_recovery_codes: None::<String>,
        two_factor_used_step: None::<u64>,
    })
    .await?;

    Ok(())
}

/// Replaces someone's recovery codes, and returns the new ones to show them once.
pub async fn renew_recovery_codes(user: &User) -> laravel::Result<Vec<String>> {
    if !user.has_two_factor() {
        invalid!(current_password => lang::get!("Turn two-factor login on first."));
    }

    let (codes, hashes) = new_recovery_codes()?;
    let mut user = user.clone();
    update!(user {
        two_factor_recovery_codes: Some(hashes)
    })
    .await?;

    Ok(codes)
}

/// Whether a code from someone's authenticator app is right and wasn't used before. A code works
/// once, also when two requests bring it at the same time.
pub async fn pass_code(user: &User, code: &str) -> laravel::Result<bool> {
    let Some(secret) = &user.two_factor_secret else {
        return Ok(false);
    };
    // Without the key that it was encrypted with, nobody may get in with a code...
    let Ok(secret) = crypt::decrypt_string(secret) else {
        invalid!(code => lang::get!(
            "Layer8 can't read your two-factor secret anymore. Use a recovery code, or ask an admin to turn two-factor login off for you."
        ));
    };
    let code: String = code.chars().filter(|character| !character.is_whitespace()).collect();

    for step in totp::steps_now() {
        if totp::code(&secret, step)? != code {
            continue;
        }

        let used = update!(User::query().filter(
            User::id.eq(user.id) & (User::two_factor_used_step.is_null() | User::two_factor_used_step.lt(step))
        ) {
            two_factor_used_step: Some(step),
        })
        .await?;

        return Ok(used == 1);
    }

    Ok(false)
}

/// Whether a recovery code is one of someone's, which then can't be used again.
pub async fn use_recovery_code(user: &User, code: &str) -> laravel::Result<bool> {
    let hash = hash(code);

    // Another code of theirs may be used at the same time, which leaves the list changed...
    for _ in 0..3 {
        let Some(stored) = User::find_or_fail(user.id).await?.two_factor_recovery_codes else {
            return Ok(false);
        };
        let mut hashes: Vec<String> = serde_json::from_str(&stored)?;
        let Some(index) = hashes.iter().position(|known| *known == hash) else {
            return Ok(false);
        };
        hashes.remove(index);

        let used = update!(User::query().filter(
            User::id.eq(user.id) & User::two_factor_recovery_codes.eq(&stored)
        ) {
            two_factor_recovery_codes: Some(serde_json::to_string(&hashes)?),
        })
        .await?;

        if used == 1 {
            return Ok(true);
        }
    }

    Ok(false)
}

/// Codes like `k3x9q-7mzp2`, and what is stored of them.
fn new_recovery_codes() -> laravel::Result<(Vec<String>, String)> {
    let codes: Vec<String> = (0..RECOVERY_CODES)
        .map(|_| {
            let code = laravel::str::random(10).to_lowercase();

            format!("{}-{}", &code[..5], &code[5..])
        })
        .collect();
    let hashes: Vec<String> = codes.iter().map(|code| hash(code)).collect();

    Ok((codes, serde_json::to_string(&hashes)?))
}

/// Recovery codes are random enough that a fast hash keeps them as safe as a slow one would.
fn hash(code: &str) -> String {
    let code: String = code
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|character| character.to_ascii_lowercase())
        .collect();

    Sha256::digest(code.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
