use std::fmt::{self, Display};

use laravel::http::client::Error;

use crate::sources::ObserveError;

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
            ObserveError::Refused(reason) => Self::Refused(reason),
            ObserveError::NothingVisible => Self::NoZone,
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
