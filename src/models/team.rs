use laravel::model::model;
use serde_json::Value;

use crate::models::Lifecycle;
use crate::models::entity::slug_from;

#[model(hooks)]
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
}

slug_from!(Team: name);

#[model(hooks)]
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
}

slug_from!(Person: name);
