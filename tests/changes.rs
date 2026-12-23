use app::actions::delete_entity;
use app::models::{Change, ChangeAction, Domain, Subdomain, User};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn the_history_lists_the_latest_changes_first(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = Domain::factory().create().await?;
    Change::record(&domain, ChangeAction::Create, "Pertama").await?;
    let deletion = delete_entity(&domain, false).await?;

    app.get("/changes")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Changes/Index")
        .has_count("changes", 2)
        .equals("restorable", json!([deletion.id]))
        .first("changes", |change| {
            change
                .equals("entity_type", "domain")
                .equals("action", "delete")
                .missing("snapshot")
                .etc()
        });

    Ok(())
}

#[laravel::test]
async fn restoring_a_domain_brings_back_what_was_detached_from_it(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = Domain::factory().create().await?;
    let subdomain = create!(Subdomain::factory() { domain: &domain }).await?;
    let deletion = delete_entity(&domain, true).await?;

    assert_eq!(Subdomain::find_or_fail(subdomain.id).await?.domain_id, None);

    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    assert_eq!(Subdomain::find_or_fail(subdomain.id).await?.domain_id, Some(domain.id));

    Ok(())
}

#[laravel::test]
async fn a_deletion_is_not_restored_over_a_newer_item(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let deletion = delete_entity(&domain, false).await?;
    create!(Domain::factory() { name: "example.com" }).await?;

    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_invalid(&["restoration"]);

    app.assert_database_count("domains", 1).await;

    Ok(())
}
