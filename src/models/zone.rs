use laravel::db;
use laravel::model::model;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::sources::ZoneRecord;

/// Everything that the DNS of a domain says, the last time that it could be read.
#[model]
pub struct ZoneCheck {
    pub id: u64,
    pub domain_id: u64,
    /// Where it was read, or `None` when public DNS was asked for the usual names, which can miss others.
    pub linked_account_id: Option<u64>,
    #[default]
    pub records: ZoneRecords,
    /// The names that aliases lead to although they don't exist.
    #[default]
    pub dead_ends: DeadEnds,
    pub checked_at: Timestamp,
}

/// What was changed in the DNS of a domain at once, which can be undone.
#[model]
pub struct ZoneEdit {
    pub id: u64,
    pub domain_id: u64,
    #[default]
    pub removed: ZoneRecords,
    #[default]
    pub added: ZoneRecords,
    /// The hosting that was told whether the email of the domain is its own, if one was.
    pub mail_account_id: Option<u64>,
    #[default]
    pub is_mail_local: bool,
    #[default]
    pub changed_by: String,
    pub changed_at: Timestamp,
    pub undone_at: Option<Timestamp>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(transparent)]
pub struct ZoneRecords(pub Vec<ZoneRecord>);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(transparent)]
pub struct DeadEnds(pub Vec<String>);
