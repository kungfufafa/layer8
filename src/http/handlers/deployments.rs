use laravel::inertia::Page;
use laravel::lang;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{App, Deployment, EntityType, Environment};

#[laravel::input(fills = Deployment)]
#[validate(authenticated)]
pub struct DeploymentInput {
    #[validate(exists(App::id), label = "app")]
    app_id: u64,
    #[validate(exists(Environment::id), label = "environment")]
    environment_id: u64,
    #[validate(max_length(255))]
    location: Option<String>,
    #[fill(skip)]
    details: Details,
}

impl DeploymentInput {
    async fn reject_duplicate(&self, id: Option<u64>) -> laravel::Result<()> {
        let is_taken = Deployment::query()
            .filter(Deployment::app_id.eq(self.app_id))
            .filter(Deployment::environment_id.eq(self.environment_id))
            .filter(match &self.location {
                Some(location) => Deployment::location.eq(location),
                None => Deployment::location.is_null(),
            })
            .filter(Deployment::id.ne(id.unwrap_or_default()))
            .exists()
            .await?;

        if is_taken {
            invalid!(app_id => lang::get!("This app is already deployed to this environment and location."));
        }

        Ok(())
    }
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Deployment, table, &request).await
}

pub(crate) async fn create_from(input: &DeploymentInput) -> laravel::Result<Deployment> {
    input.reject_duplicate(None).await?;

    inventory::save_new_entity(&input.details, async { create!(Deployment { ..input }).await }).await
}

pub async fn store(Valid(input): Valid<DeploymentInput>) -> laravel::Result<Redirect> {
    input.reject_duplicate(None).await?;
    let saved = inventory::created(&input.details, async { create!(Deployment { ..&input }).await }).await;

    inventory::or_taken(saved, input.reject_duplicate(None)).await
}

pub async fn update(mut deployment: Deployment, Valid(input): Valid<DeploymentInput>) -> laravel::Result<Redirect> {
    let id = Some(deployment.id);
    input.reject_duplicate(id).await?;
    let saved = inventory::updated((&deployment).into(), &input.details, async {
        update!(deployment { ..&input }).await
    })
    .await;

    inventory::or_taken(saved, input.reject_duplicate(id)).await
}

pub async fn destroy(deployment: Deployment, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&deployment, options).await
}
