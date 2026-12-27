use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::prelude::*;

use crate::graph::Graph;
use crate::http::inventory::toast;
use crate::models::{GraphKind, GraphSetting};

#[laravel::input]
#[validate(authenticated)]
pub struct SettingsInput {
    #[validate(min_value(1), max_value(365), label = "expiry warning")]
    domain_expiry_warn_days: i64,
    #[validate(min_value(1), max_value(3650), label = "restore test")]
    restore_test_max_days: i64,
    #[validate(min_value(1), max_value(3650), label = "data check")]
    verification_max_days: Option<i64>,
    auto_apply_sync: Option<bool>,
}

pub async fn edit() -> laravel::Result<Page> {
    let kinds = GraphKind::query()
        .order_by(GraphKind::category)
        .order_by(GraphKind::label)
        .get()
        .await?;
    let graph = Graph::visible().await?;

    Ok(inertia::render(
        "Settings/Edit",
        props! {
            kinds,
            "directory" => graph.directory(),
            "domain_expiry_warn_days" => GraphSetting::days("domain_expiry_warn_days", 30).await?,
            "restore_test_max_days" => GraphSetting::days("restore_test_max_days", 90).await?,
            "verification_max_days" => GraphSetting::days("verification_max_days", 90).await?,
            "auto_apply_sync" => GraphSetting::flag("auto_apply_sync", true).await?,
        },
    ))
}

pub async fn update(Valid(input): Valid<SettingsInput>) -> laravel::Result<Redirect> {
    GraphSetting::set("domain_expiry_warn_days", input.domain_expiry_warn_days).await?;
    GraphSetting::set("restore_test_max_days", input.restore_test_max_days).await?;

    if let Some(days) = input.verification_max_days {
        GraphSetting::set("verification_max_days", days).await?;
    }

    if let Some(enabled) = input.auto_apply_sync {
        GraphSetting::set_flag("auto_apply_sync", enabled).await?;
    }

    toast(&lang::get!("The settings were saved."))
}
