use std::fmt;

use serde::Serialize;
use serde_json::Value;

use crate::graph::Graph;
use crate::models::EntityKey;

/// Where what someone is told comes from, so that whoever sees only part of the inventory is told it
/// only when they see that.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// The label of an item, which is built from its parents too. A part says it in its own words.
    Label(EntityKey),
    /// What these items hold, which only whoever sees all of them may read.
    Items(Vec<EntityKey>),
    /// Words that no item holds, which anyone may read.
    Nobody,
    /// What a provider or a server read about the item that it's said of, and that is no item of the
    /// inventory, such as a target, an address, or a date.
    Reading,
    /// The name of the account that read the item that it's said of. A part has no accounts.
    Account,
    /// Why a backup failed, or trying out its restore, which only whoever was given its storage reads. A
    /// part says what it holds of that backup.
    Failure { backup: u64, of_restore: bool },
    /// Why the second copy of a backup failed, which only whoever was given the storage of the copy reads.
    CopyFailure(u64),
}

impl Source {
    pub fn items(&self) -> &[EntityKey] {
        match self {
            Self::Label(key) => std::slice::from_ref(key),
            Self::Items(keys) => keys,
            Self::Nobody | Self::Reading | Self::Account | Self::Failure { .. } | Self::CopyFailure(_) => &[],
        }
    }
}

/// What a step says, with the items that it is taken from, so that it's told only to whoever sees them.
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub text: String,
    pub from: Source,
}

impl Words {
    pub fn label(graph: &Graph, key: impl Into<EntityKey>) -> Self {
        let key = key.into();

        Self {
            text: graph.label(key),
            from: Source::Label(key),
        }
    }

    pub fn of(item: impl Into<EntityKey>, text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            from: Source::Items(vec![item.into()]),
        }
    }

    pub fn fixed(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            from: Source::Nobody,
        }
    }
}

impl Serialize for Words {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.text.serialize(serializer)
    }
}

/// A value that a difference, a report, or a problem says, with where it comes from.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub value: Value,
    pub from: Source,
}

impl Said {
    pub fn label(graph: &Graph, key: impl Into<EntityKey>) -> Self {
        let key = key.into();

        Self {
            value: graph.label(key).into(),
            from: Source::Label(key),
        }
    }

    /// The label of an item, or nothing when there is none.
    pub fn name(graph: &Graph, key: Option<EntityKey>) -> Self {
        key.map_or_else(Self::nothing, |key| Self::label(graph, key))
    }

    pub fn of(item: impl Into<EntityKey>, value: impl Into<Value>) -> Self {
        Self::items([item.into()], value)
    }

    pub fn items(items: impl IntoIterator<Item = EntityKey>, value: impl Into<Value>) -> Self {
        Self {
            value: value.into(),
            from: Source::Items(items.into_iter().collect()),
        }
    }

    pub fn read(value: impl Into<Value>) -> Self {
        Self {
            value: value.into(),
            from: Source::Reading,
        }
    }

    pub fn account(name: &str) -> Self {
        Self {
            value: name.into(),
            from: Source::Account,
        }
    }

    pub fn fixed(value: impl Into<Value>) -> Self {
        Self {
            value: value.into(),
            from: Source::Nobody,
        }
    }

    pub fn nothing() -> Self {
        Self::fixed(Value::Null)
    }

    pub fn failure(backup: u64, reason: &str, of_restore: bool) -> Self {
        Self {
            value: reason.into(),
            from: Source::Failure { backup, of_restore },
        }
    }

    pub fn copy_failure(copy: u64, reason: &str) -> Self {
        Self {
            value: reason.into(),
            from: Source::CopyFailure(copy),
        }
    }

    /// Several values one after another, which come from everything that those come from.
    pub fn joined(parts: &[Said], separator: &str) -> Self {
        let texts: Vec<String> = parts.iter().map(Said::to_string).collect();
        let items = parts.iter().flat_map(|part| part.from.items().to_vec());

        Self::items(items, texts.join(separator))
    }

    pub fn words(words: &Words) -> Self {
        Self {
            value: words.text.clone().into(),
            from: words.from.clone(),
        }
    }
}

impl Said {
    /// What it says as text, such as the name of its source.
    pub fn as_str(&self) -> &str {
        self.value.as_str().unwrap_or_default()
    }
}

impl fmt::Display for Said {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match &self.value {
            Value::String(text) => formatter.write_str(text),
            value => write!(formatter, "{value}"),
        }
    }
}

impl Serialize for Said {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.value.serialize(serializer)
    }
}
