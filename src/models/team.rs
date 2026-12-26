use laravel::model::model;
use laravel::time::Timestamp;
use serde::Deserialize;
use serde_json::Value;

use crate::models::Lifecycle;
use crate::models::entity::slug_from;

#[model(hooks)]
#[derive(Deserialize)]
pub struct Team {
    pub id: u64,
    #[default]
    pub slug: String,
    pub name: String,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(Team: name);

#[model(hooks)]
#[derive(Deserialize)]
pub struct Person {
    pub id: u64,
    #[default]
    pub slug: String,
    pub name: String,
    #[default]
    pub active: bool,
    #[default]
    pub lifecycle: Lifecycle,
    #[default]
    pub tags: String,
    #[default]
    pub notes: String,
    #[default]
    pub attributes: Value,
    #[serde(skip)]
    pub created_at: Option<Timestamp>,
}

slug_from!(Person: name);
