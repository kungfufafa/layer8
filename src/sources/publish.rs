use std::fmt::{self, Display};

use laravel::http::client::Error;

use crate::sources::{Access, ObserveError, ZoneRecord, edit_zone, general_type, read_zone};

/// One record to add, change, or remove at the provider that hosts a domain's DNS.
#[derive(Clone, Debug)]
pub struct RecordChange {
    pub zone: String,
    pub hostname: String,
    pub record_type: String,
    pub before: Option<String>,
    pub after: Option<String>,
    pub proxied: Option<bool>,
    /// Every target that the inventory has for this name and type.
    pub recorded: Vec<String>,
}

/// What is left to do, with positions in the list of targets that the provider has now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    Add,
    Replace(usize),
    Remove(usize),
    Keep(usize),
    Nothing,
}

#[derive(Debug)]
pub enum PublishError {
    /// The provider has targets that the inventory doesn't know about.
    Outdated(Vec<String>),
    /// The provider doesn't have the domain anymore.
    NoZone,
    /// The provider showed another certificate than the one that was trusted.
    Untrusted,
    /// The provider answered with what it didn't like.
    Refused(String),
    Request(Error),
}

impl RecordChange {
    pub(super) fn step(&self, current: &[String]) -> Result<Step, PublishError> {
        let position = |target: &str| current.iter().position(|current| current == target);
        let before = self.before.as_deref().and_then(position);

        let Some(after) = &self.after else {
            return Ok(before.map_or(Step::Nothing, Step::Remove));
        };

        Ok(match (before, position(after)) {
            (Some(before), Some(after)) if before != after => Step::Remove(before),
            (_, Some(after)) => Step::Keep(after),
            (Some(before), None) => Step::Replace(before),
            (None, None) if current.iter().all(|target| self.recorded.contains(target)) => Step::Add,
            (None, None) => return Err(PublishError::Outdated(current.to_vec())),
        })
    }
}

/// Changes one record wherever a whole zone can be read and edited.
pub(super) async fn edit_record(access: &Access, change: &RecordChange) -> Result<(), PublishError> {
    let current: Vec<ZoneRecord> = read_zone(access, &change.zone)
        .await?
        .into_iter()
        .filter(|record| record.name == change.hostname && general_type(&record.record_type) == change.record_type)
        .collect();
    let targets: Vec<String> = current.iter().map(|record| record.content.clone()).collect();
    let after = |record_type: &str| {
        let after = change.after.iter();

        after
            .map(|target| ZoneRecord::new(&change.hostname, record_type, target))
            .collect::<Vec<_>>()
    };

    match change.step(&targets)? {
        Step::Add => {
            let is_whole_domain = change.hostname == change.zone;
            let record_type = match change.record_type.as_str() {
                "CNAME" if is_whole_domain && access.source.has_alias_records() => "ALIAS",
                record_type => record_type,
            };

            edit_zone(access, &change.zone, &[], &after(record_type)).await
        }
        Step::Replace(index) => {
            let after: Vec<_> = after(&current[index].record_type)
                .into_iter()
                .map(|record| record.with_ttl(current[index].ttl))
                .collect();

            edit_zone(access, &change.zone, &current[index..=index], &after).await
        }
        Step::Remove(index) => edit_zone(access, &change.zone, &current[index..=index], &[]).await,
        Step::Keep(_) | Step::Nothing => Ok(()),
    }
}

impl From<Error> for PublishError {
    fn from(error: Error) -> Self {
        Self::Request(error)
    }
}

impl From<ObserveError> for PublishError {
    fn from(error: ObserveError) -> Self {
        match error {
            ObserveError::Request(error) => Self::Request(error),
            ObserveError::Untrusted(_) => Self::Untrusted,
            ObserveError::Refused(reason) | ObserveError::NotAllowed(reason) => Self::Refused(reason),
            ObserveError::NothingVisible | ObserveError::Incomplete => Self::NoZone,
        }
    }
}

impl Display for PublishError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Outdated(targets) => write!(formatter, "the provider has {}", targets.join(", ")),
            Self::NoZone => write!(formatter, "the provider doesn't have this domain"),
            Self::Untrusted => write!(formatter, "the certificate isn't trusted"),
            Self::Refused(reason) => write!(formatter, "{reason}"),
            Self::Request(error) => error.fmt(formatter),
        }
    }
}
