use std::fs;
use std::path::{Path, PathBuf};

use app::models::{BackupDestination, Change, ChangeAction, DestinationKind, LinkedAccount, SshKey, SubjectType, User};
use app::support::credentials::{self, encrypted_columns};
use app::support::own_database::{Database, Engine};
use laravel::crypt::{Cipher, Encrypter};
use laravel::db::{self, AssertSqlSafe, Json};
use laravel::model::create;
use laravel::testing::prelude::*;
use regex::Regex;
use serde_json::Value;

const OLD_KEY: &str = "base64:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
const NEW_KEY: &str = "base64:AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=";
const LOST_KEY: &str = "base64:AwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwM=";

/// After APP_KEY was changed, with the old key kept to read what it encrypted.
fn rotated() -> Application {
    app::testing::configure()
        .with_env("APP_KEY", NEW_KEY)
        .with_env("APP_PREVIOUS_KEYS", OLD_KEY)
        .create()
}

fn with(key: &str) -> Encrypter {
    Encrypter::new(key, Cipher::Aes256Cbc).expect("the test keys are valid")
}

#[laravel::test(app = rotated)]
async fn secrets_are_encrypted_again_with_the_new_key(app: Application) -> laravel::Result<()> {
    let account = create!(LinkedAccount::factory() {
        token: with(OLD_KEY).encrypt_string("cloudflare-token")?
    })
    .await?;
    let user = create!(User::factory() {
        two_factor_secret: Some(with(OLD_KEY).encrypt_string("JBSWY3DPEHPK3PXP")?)
    })
    .await?;
    let key = SshKey::current().await?;

    app.command("credentials:reencrypt")
        .await
        .assert_successful()
        .assert_error_output_contains("2");

    let only_new = with(NEW_KEY);
    let account = LinkedAccount::find_or_fail(account.id).await?;
    assert_eq!(only_new.decrypt_string(&account.token)?, "cloudflare-token");
    let user = User::find_or_fail(user.id).await?;
    assert_eq!(
        only_new.decrypt_string(user.two_factor_secret.as_deref().unwrap_or_default())?,
        "JBSWY3DPEHPK3PXP"
    );
    assert_eq!(SshKey::find_or_fail(key.id).await?.private_key, key.private_key);

    app.command("credentials:reencrypt")
        .await
        .assert_successful()
        .assert_error_output_contains("0");

    Ok(())
}

#[laravel::test(app = rotated)]
async fn secrets_that_no_key_opens_are_named_and_kept(app: Application) -> laravel::Result<()> {
    let lost = with(LOST_KEY).encrypt_string("gone")?;
    let account = create!(LinkedAccount::factory() {
        name: "Cloudflare kantor",
        token: lost.clone()
    })
    .await?;
    let user = create!(User::factory() {
        two_factor_secret: Some(with(OLD_KEY).encrypt_string("JBSWY3DPEHPK3PXP")?)
    })
    .await?;

    app.command("credentials:reencrypt")
        .await
        .assert_exit_code(1)
        .assert_output_contains("linked_accounts")
        .assert_output_contains("Cloudflare kantor");

    assert_eq!(LinkedAccount::find_or_fail(account.id).await?.token, lost);
    let user = User::find_or_fail(user.id).await?;
    let secret = with(NEW_KEY).decrypt_string(user.two_factor_secret.as_deref().unwrap_or_default());
    assert!(secret.is_ok(), "what a key opens is encrypted again anyway");
    assert_eq!(credentials::unreadable().await?.credentials.len(), 1);

    Ok(())
}

/// A login that the running Layer8 renews between the read of the rows and the write of one of them stays renewed.
/// A trigger renews the second login here once the first is encrypted again.
#[laravel::test(app = rotated)]
async fn a_login_renewed_meanwhile_stays_renewed(app: Application) -> laravel::Result<()> {
    let first = create!(LinkedAccount::factory() {
        token: with(OLD_KEY).encrypt_string("first")?
    })
    .await?;
    let second = create!(LinkedAccount::factory() {
        token: with(OLD_KEY).encrypt_string("second")?
    })
    .await?;
    let renewed = with(NEW_KEY).encrypt_string("renewed")?;
    let renew = format!(
        "UPDATE linked_accounts SET token = '{renewed}' WHERE id = {}",
        second.id
    );
    let trigger = match Database::current().await.map_err(laravel::Error::msg)?.engine {
        Engine::Sqlite => vec![format!(
            "CREATE TRIGGER renew AFTER UPDATE OF token ON linked_accounts WHEN NEW.id = {} BEGIN {renew}; END",
            first.id
        )],
        Engine::Postgres => vec![
            format!(
                "CREATE OR REPLACE FUNCTION renew() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN {renew}; RETURN NULL; END $$"
            ),
            format!(
                "CREATE TRIGGER renew AFTER UPDATE OF token ON linked_accounts FOR EACH ROW WHEN (NEW.id = {}) EXECUTE FUNCTION renew()",
                first.id
            ),
        ],
        // A trigger of MySQL may not change the table that it fires on.
        Engine::Mysql | Engine::Mariadb => return Ok(()),
    };
    for statement in trigger {
        db::default_connection()?
            .query(AssertSqlSafe(statement))
            .statement()
            .await?;
    }

    app.command("credentials:reencrypt").await.assert_successful();

    let only_new = with(NEW_KEY);
    let token = |account: LinkedAccount| only_new.decrypt_string(&account.token);
    assert_eq!(token(LinkedAccount::find_or_fail(first.id).await?)?, "first");
    assert_eq!(token(LinkedAccount::find_or_fail(second.id).await?)?, "renewed");

    Ok(())
}

/// A change in the history that hid a value, as a sync of a storage writes it.
async fn hidden_change(storage: &BackupDestination, key: &str, hidden: &Value) -> laravel::Result<Change> {
    create!(Change {
        subject_type: SubjectType::Storage,
        subject_id: storage.id,
        subject_name: storage.name.clone(),
        action: ChangeAction::Update,
        summary: "Password diganti",
        diff: Json(serde_json::from_value(
            json!([{ "field": "password", "hidden": true }])
        )?),
        secret_diff: with(key).encrypt(hidden)?,
        source: "NAS kantor",
    })
    .await
}

/// The history can be long and keeps no logins or keys, so it's encrypted again a part at a time, counted apart,
/// and keeps all else that it says.
#[laravel::test(app = rotated)]
async fn the_history_is_encrypted_again_apart_from_logins_and_keys(app: Application) -> laravel::Result<()> {
    let storage = create!(BackupDestination {
        name: "NAS kantor",
        kind: DestinationKind::Sftp,
        config: with(NEW_KEY).encrypt_string("[nas]\ntype = sftp\n")?,
    })
    .await?;
    let hidden = json!([{ "field": "password", "before": "lama", "after": "baru" }]);
    // More than are read at once...
    for _ in 0..501 {
        hidden_change(&storage, OLD_KEY, &hidden).await?;
    }
    let history = || async { Change::query().order_by(Change::id).get().await };
    let kept = json!(history().await?);

    app.command("credentials:reencrypt")
        .await
        .assert_successful()
        .assert_error_output_contains("0 rahasia")
        .assert_error_output_contains("501 perubahan");

    let changes = history().await?;
    assert_eq!(json!(changes), kept);
    for change in &changes {
        let opened: Value = with(NEW_KEY).decrypt(change.secret_diff.as_deref().unwrap_or_default())?;
        assert_eq!(opened, hidden);
    }

    hidden_change(&storage, LOST_KEY, &hidden).await?;
    app.command("credentials:reencrypt")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("1 perubahan")
        .assert_output_missing("change_history");
    let unopened = credentials::unreadable().await?;
    assert_eq!((unopened.credentials.len(), unopened.history), (0, 1));

    Ok(())
}

#[laravel::test(app = rotated)]
async fn a_fingerprint_tells_the_keys_apart(_app: Application) -> laravel::Result<()> {
    let fingerprints = credentials::fingerprints()?;

    assert_eq!(fingerprints.len(), 2);
    assert_ne!(fingerprints[0], fingerprints[1]);
    assert_eq!(fingerprints[0], credentials::fingerprint(with(NEW_KEY).key()));
    assert_eq!(fingerprints[0].len(), 12);

    Ok(())
}

/// A secret that `credentials:reencrypt` doesn't know of is lost once its key is forgotten. What the session
/// holds while someone logs in is needed only for minutes.
#[test]
fn every_encrypted_column_is_listed() -> laravel::Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let assigned = Regex::new(r"(\w+)\s*[:=]\s*[^:;=]*?(crypt::encrypt|Encrypted<)|crypt::encrypt\w*\(&?(\w+)\)")?;
    let mut unlisted = Vec::new();

    for path in rust_files(&root.join("src"))
        .into_iter()
        .chain(rust_files(&root.join("database")))
    {
        let source = fs::read_to_string(&path)?;
        let mentions = |model: &str| Regex::new(&format!(r"\b{model}\b")).is_ok_and(|name| name.is_match(&source));

        let lines: Vec<&str> = source.lines().collect();

        for (number, line) in lines.iter().enumerate() {
            let code = line.trim_start();
            let is_in_session = lines[number.saturating_sub(2)..=number]
                .iter()
                .any(|line| line.contains("session.put("));
            if code.starts_with("//")
                || is_in_session
                || !(code.contains("crypt::encrypt") || code.contains("Encrypted<"))
            {
                continue;
            }

            let column = assigned
                .captures(code)
                .and_then(|captures| captures.get(1).or_else(|| captures.get(3)))
                .map(|column| column.as_str().to_owned());
            let is_listed = column.is_some_and(|column| {
                encrypted_columns()
                    .iter()
                    .any(|listed| listed.column == column && mentions(listed.model))
            });

            if !is_listed {
                let path = path.strip_prefix(root).unwrap_or(&path).display().to_string();
                unlisted.push(format!("{path}:{}: {code}", number + 1));
            }
        }
    }

    assert!(
        unlisted.is_empty(),
        "Add what these encrypt to encrypted_columns() in src/support/credentials.rs, and assign it to its \
         column on the same line: {unlisted:#?}"
    );

    Ok(())
}

fn rust_files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };

    entries
        .flatten()
        .flat_map(|entry| {
            let path = entry.path();

            if path.is_dir() {
                rust_files(&path)
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                vec![path]
            } else {
                Vec::new()
            }
        })
        .collect()
}
