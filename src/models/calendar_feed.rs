use laravel::model::model;
use laravel::time::Timestamp;

/// Someone's own address for a calendar of renewals. Only a hash of its token is kept, so that the database alone
/// opens no calendar.
#[model]
pub struct CalendarFeed {
    pub id: u64,
    pub user_id: u64,
    #[serde(skip)]
    pub token_hash: String,
    pub created_at: Timestamp,
    pub read_at: Option<Timestamp>,
}
