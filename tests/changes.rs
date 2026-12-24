use app::actions::delete_entity;
use app::models::{
    Change, ChangeAction, ComputeCategory, ComputeNode, Deployment, Domain, Environment, Hop, HopCategory, HopListener,
    HopRule, Subdomain, User,
};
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

#[laravel::test]
async fn several_items_are_deleted_and_restored_together(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let hop = async |name: &str| {
        create!(Hop {
            name,
            category: HopCategory::Proxy
        })
        .await
    };
    let (first, second, kept) = (hop("nginx-1").await?, hop("nginx-2").await?, hop("nginx-3").await?);
    let listener = create!(HopListener { hop: &first }).await?;
    let rule = create!(HopRule {
        listener: &listener,
        target_hop: &second
    })
    .await?;
    let input = json!({ "entity_type": "hop", "ids": [first.id, second.id] });

    app.post("/deletions")
        .json(&input)
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("usage", "Masih dipakai: 1 listener, 1 aturan hop.")]);

    app.assert_database_count("hops", 3).await;

    app.post("/deletions")
        .json(json!({ "force": true, "entity_type": "hop", "ids": [first.id, second.id] }))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    app.assert_database_count("hops", 1).await;
    app.assert_model_exists(&kept).await;
    app.assert_database_empty("hop_rules").await;

    let deletion = Change::query().latest(Change::id).first_or_fail().await?;
    assert_eq!(deletion.summary, "2 item dihapus: nginx-1, nginx-2.");

    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    app.assert_database_count("hops", 3).await;
    assert_eq!(HopRule::find_or_fail(rule.id).await?.target_hop_id, Some(second.id));

    let restoration = Change::query().latest(Change::id).first_or_fail().await?;
    assert_eq!(restoration.summary, "2 item dipulihkan.");

    Ok(())
}

#[laravel::test]
async fn nothing_is_deleted_while_one_of_the_items_can_not_be(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let used = create!(Environment::factory() { name: "Production" }).await?;
    let unused = create!(Environment::factory() { name: "Staging" }).await?;
    create!(Deployment::factory() { environment: &used }).await?;

    app.post("/deletions")
        .json(json!({ "entity_type": "environment", "ids": [used.id, unused.id], "force": true }))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[(
            "restricted",
            "Production belum bisa dihapus karena masih dipakai: 1 deployment. Pindahkan atau hapus dulu.",
        )]);

    app.assert_model_exists(&unused).await;

    Ok(())
}

#[laravel::test]
async fn a_deleted_listener_comes_back_with_its_rules(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let hop = create!(Hop {
        name: "nginx",
        category: HopCategory::Proxy
    })
    .await?;
    let listener = create!(HopListener { hop: &hop }).await?;
    let rule = create!(HopRule { listener: &listener }).await?;
    let deletion = delete_entity(&listener, true).await?;

    app.assert_model_missing(&rule).await;

    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    app.assert_model_exists(&rule).await;

    Ok(())
}

#[laravel::test]
async fn an_environment_with_only_servers_can_be_deleted(app: Application) -> laravel::Result<()> {
    let environment = Environment::factory().create().await?;
    let server = create!(ComputeNode {
        name: "vm-app",
        category: ComputeCategory::Host,
        environment: &environment
    })
    .await?;

    delete_entity(&environment, true).await?;

    app.assert_model_missing(&environment).await;
    assert_eq!(ComputeNode::find_or_fail(server.id).await?.environment_id, None);

    Ok(())
}
