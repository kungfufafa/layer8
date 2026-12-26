use laravel::model::{create, model};
use laravel::time::civil::Date;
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

    pub async fn date(key: &str) -> laravel::Result<Option<Date>> {
        let setting = Self::find(key).await?;

        Ok(setting.and_then(|setting| setting.value.parse().ok()))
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

    pub async fn flag(key: &str, default: bool) -> laravel::Result<bool> {
        let setting = Self::find(key).await?;

        Ok(match setting.as_ref().map(|s| s.value.as_str()) {
            Some("1" | "true") => true,
            Some("0" | "false") => false,
            _ => default,
        })
    }

    pub async fn set_flag(key: &str, enabled: bool) -> laravel::Result<()> {
        Self::update_or_create(
            Self::key.eq(key),
            create!(Self {
                value: if enabled { "true" } else { "false" },
                ..
            }),
        )
        .await?;

        Ok(())
    }
}
