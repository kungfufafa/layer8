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
}

pub async fn edit() -> laravel::Result<Page> {
    let kinds = GraphKind::query()
        .order_by(GraphKind::category)
        .order_by(GraphKind::label)
        .get()
        .await?;
    let graph = Graph::load().await?;

    Ok(inertia::render(
        "Settings/Edit",
        props! {
            kinds,
            "directory" => graph.directory(),
            "domain_expiry_warn_days" => GraphSetting::days("domain_expiry_warn_days", 30).await?,
            "restore_test_max_days" => GraphSetting::days("restore_test_max_days", 90).await?,
        },
    ))
}

pub async fn update(Valid(input): Valid<SettingsInput>) -> laravel::Result<Redirect> {
    GraphSetting::set("domain_expiry_warn_days", input.domain_expiry_warn_days).await?;
    GraphSetting::set("restore_test_max_days", input.restore_test_max_days).await?;

    toast(&lang::get!("The settings were saved."))
}
