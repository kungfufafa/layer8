use app::models::{Domain, Environment, GraphKind, User};
use app::seeders;
use laravel::testing::prelude::*;

#[laravel::test]
async fn seeding_creates_master_data_and_no_users(app: Application) -> laravel::Result<()> {
    app.seed(seeders::database).await;

    app.assert_database_count("users", 0).await;
    assert!(!User::query().exists().await?);

    app.assert_database_has("graph_kinds", json!({ "category": "provider", "kind": "registrar" }))
        .await;
    app.assert_database_has("graph_kinds", json!({ "category": "data_store", "kind": "postgresql" }))
        .await;
    app.assert_database_has("graph_kinds", json!({ "category": "runtime", "kind": "php_fpm" }))
        .await;
    app.assert_database_has("environments", json!({ "name": "Production" }))
        .await;
    app.assert_database_has("environments", json!({ "name": "Staging" }))
        .await;
    app.assert_database_has("environments", json!({ "name": "Development" }))
        .await;
    app.assert_database_has("graph_settings", json!({ "key": "restore_test_max_days" }))
        .await;
    app.assert_database_has("stack_templates", json!({ "slug": "web-shared-hop" }))
        .await;

    Ok(())
}

#[laravel::test]
async fn seeding_twice_does_not_duplicate_master_data(app: Application) -> laravel::Result<()> {
    seeders::master().await?;

    let kinds = GraphKind::query().count().await?;
    let environments = Environment::query().count().await?;

    seeders::master().await?;
    seeders::database().await?;

    assert_eq!(GraphKind::query().count().await?, kinds);
    assert_eq!(Environment::query().count().await?, environments);
    app.assert_database_count("users", 0).await;
    app.assert_database_count("environments", 3).await;

    Ok(())
}

#[laravel::test]
async fn seeding_again_leaves_master_data_alone_once_someone_uses_it(app: Application) -> laravel::Result<()> {
    seeders::database().await?;
    User::factory().create().await?;
    Environment::query()
        .filter(Environment::name.eq("Development"))
        .delete()
        .await?;
    GraphKind::query()
        .filter(GraphKind::kind.eq("registrar"))
        .delete()
        .await?;

    seeders::database().await?;

    app.assert_database_missing("environments", json!({ "name": "Development" }))
        .await;
    app.assert_database_missing("graph_kinds", json!({ "kind": "registrar" }))
        .await;

    Ok(())
}

#[laravel::test]
async fn inventory_example_data_can_run_on_master_data_and_is_safe_to_repeat(app: Application) -> laravel::Result<()> {
    seeders::master().await?;
    seeders::inventory().await?;

    app.assert_database_has("domains", json!({ "name": "example.net" }))
        .await;
    let domains = Domain::query().count().await?;

    seeders::inventory().await?;

    assert_eq!(Domain::query().count().await?, domains);
    app.assert_database_count("users", 0).await;

    Ok(())
}
