use laravel::lang;
use laravel::model::create;
use laravel::prelude::*;
use laravel::str::Str;
use laravel::validation::invalid;

use crate::http::inventory::toast;
use crate::models::GraphKind;

#[laravel::input]
#[validate(authenticated)]
pub struct KindInput {
    #[validate(one_of([
        "hop", "compute", "framework", "runtime", "data_store", "data_resource", "external_service", "policy",
        "provider",
    ]))]
    category: String,
    #[validate(max_length(50), label = "name")]
    label: String,
}

pub async fn store(Valid(input): Valid<KindInput>) -> laravel::Result<Redirect> {
    let kind = input.label.slug().replace('-', "_");

    let is_taken = GraphKind::query()
        .filter(GraphKind::category.eq(&input.category) & GraphKind::kind.eq(&kind))
        .exists()
        .await?;

    if kind.is_empty() || !kind.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
        invalid!(label => lang::get!("The :attribute field is invalid.", attribute = "name"));
    }

    if is_taken {
        invalid!(label => lang::get!("This kind is already on the list."));
    }

    let kind = create!(GraphKind {
        category: &input.category,
        kind,
        label: &input.label,
    })
    .await?;

    toast(&lang::get!(":name was added.", name = kind.label))
}

pub async fn destroy(Params(kind): Params<u64>) -> laravel::Result<Redirect> {
    let kind = GraphKind::find_or_fail(kind).await?;
    let summary = lang::get!(":name was deleted.", name = kind.label);
    kind.delete().await?;

    toast(&summary)
}
