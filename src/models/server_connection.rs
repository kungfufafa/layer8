use laravel::crypt;
use laravel::model::{create, model};
use laravel::time::Timestamp;

use crate::models::SyncFailure;
use crate::sources::{ServerDiscovery, Specs};
use crate::support::ssh::{self, Login};

/// How Layer8 gets into a server over SSH, and what it read there.
#[model]
pub struct ServerConnection {
    pub id: u64,
    pub compute_node_id: u64,
    pub host: String,
    pub port: u16,
    pub username: String,
    /// How the server identified itself the first time.
    #[default]
    #[serde(skip)]
    pub host_key: String,
    #[default]
    pub specs: Specs,
    #[default]
    pub discovery: ServerDiscovery,
    pub read_at: Option<Timestamp>,
    /// Why the latest attempt failed, while `specs` still holds what was read before.
    pub failure: Option<SyncFailure>,
}

/// The key that servers let Layer8 in with.
#[model]
pub struct SshKey {
    pub id: u64,
    pub name: String,
    pub public_key: String,
    /// Encrypted, and only decrypted when it's used.
    #[serde(skip)]
    pub private_key: String,
}

impl ServerConnection {
    pub fn login(&self) -> Login {
        Login {
            host: self.host.clone(),
            port: self.port,
            username: self.username.clone(),
            host_key: self.host_key.clone(),
        }
    }
}

impl SshKey {
    const NAME: &str = "layer8";

    /// Returns the key of this installation, which is made the first time it's needed.
    pub async fn current() -> laravel::Result<Self> {
        if let Some(key) = Self::query().filter(Self::name.eq(Self::NAME)).first().await? {
            return Ok(key);
        }

        let (public_key, private_key) = ssh::generate_key(Self::NAME)?;

        Self::first_or_create(
            Self::name.eq(Self::NAME),
            create!(Self {
                public_key,
                private_key: crypt::encrypt_string(&private_key)?,
                ..
            }),
        )
        .await
    }

    pub fn decrypted(&self) -> laravel::Result<String> {
        crypt::decrypt_string(&self.private_key)
    }
}
