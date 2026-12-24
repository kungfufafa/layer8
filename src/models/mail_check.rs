use laravel::model::model;
use laravel::time::Timestamp;

use crate::sources::MailRecords;

/// What public DNS said about the email of a domain, the last time that it could be read.
#[model]
pub struct MailCheck {
    pub id: u64,
    pub domain_id: u64,
    #[default]
    pub records: MailRecords,
    pub checked_at: Timestamp,
}
