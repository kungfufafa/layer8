use laravel::model::model;
use laravel::time::Timestamp;

/// A link that lets someone choose a new password. Only a hash of its token is kept, so that the
/// database alone opens nobody's account.
#[model]
pub struct PasswordReset {
    pub id: u64,
    pub user_id: u64,
    pub token_hash: String,
    pub expires_at: Timestamp,
}
