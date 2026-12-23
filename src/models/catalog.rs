use laravel::model::{create, model};
use serde_json::Value;

#[model]
pub struct GraphKind {
    pub id: u64,
    pub category: String,
    pub kind: String,
    pub label: String,
}

#[model]
pub struct StackTemplate {
    pub id: u64,
    pub slug: String,
    pub name: String,
    #[default]
    pub description: String,
    #[default]
    pub definition: Value,
}

#[model]
pub struct GraphSetting {
    #[key]
    pub key: String,
    pub value: String,
}

impl GraphSetting {
    pub async fn days(key: &str, default: i64) -> laravel::Result<i64> {
        let setting = Self::find(key).await?;

        Ok(setting
            .and_then(|setting| setting.value.parse().ok())
            .unwrap_or(default))
    }
    pub async fn set(key: &str, days: i64) -> laravel::Result<()> {
        Self::update_or_create(
            Self::key.eq(key),
            create!(Self {
                value: days.to_string(),
                ..
            }),
        )
        .await?;

        Ok(())
    }
}
