use laravel::prelude::*;

use crate::actions::{TemplateInput, apply_template};
use crate::http::inventory::toast_of;
use crate::models::StackTemplate;

pub async fn store(Params(template): Params<u64>, Valid(input): Valid<TemplateInput>) -> laravel::Result<Redirect> {
    let template = StackTemplate::find_or_fail(template).await?;
    let change = apply_template(&template, &input).await?;

    toast_of(change).await
}
