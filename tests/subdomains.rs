use app::actions::relate;
use app::models::{
    Change, ChangeAction, DnsRecord, Domain, FieldMeta, FieldState, Lifecycle, Project, Relation, RelationType,
    Subdomain, User,
};
use laravel::model::create;
use laravel::testing::prelude::*;

fn subdomain(hostname: &str) -> serde_json::Value {
    json!({ "hostname": hostname, "details": { "lifecycle": "active" } })
}

#[laravel::test]
async fn the_index_lists_subdomains_with_their_path_and_domain(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let api = create!(Subdomain::factory() { hostname: "api.example.com", domain: &domain }).await?;
    create!(DnsRecord {
        subdomain: &api,
        record_type: "A",
        target: "192.0.2.10"
    })
    .await?;

    app.get("/subdomains")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Inventory/Index")
        .equals("type", "subdomain")
        .has_count("items.data", 1)
        .first("items.data", |item| {
            item.equals("label", "api.example.com")
                .equals("facts.trace.status", "error")
                .equals("facts.trace.steps.0.label", "192.0.2.10")
                .etc()
        });

    Ok(())
}

#[laravel::test]
async fn adding_a_subdomain_derives_its_domain(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory() { name: "Rani" }).await?;

    app.post("/subdomains")
        .acting_as(&user)
        .json(json!({
            "hostname": " Shop.Example.co.id ",
            "details": { "lifecycle": "planned", "tags": "web", "notes": "" },
        }))
        .await
        .assert_redirect();

    let subdomain = Subdomain::query()
        .with(Subdomain::domain)
        .filter(Subdomain::hostname.eq("shop.example.co.id"))
        .first_or_fail()
        .await?;

    assert_eq!(subdomain.slug, "shop-example-co-id");
    assert_eq!(subdomain.lifecycle, Lifecycle::Planned);
    assert_eq!(subdomain.tags, "web");
    assert_eq!(subdomain.notes, "");
    assert_eq!(
        subdomain.domain.as_ref().map(|domain| domain.name.as_str()),
        Some("example.co.id")
    );

    let changes = Change::query().order_by(Change::id).get().await?;
    let changes: Vec<_> = changes
        .iter()
        .map(|change| (change.summary.as_str(), change.changed_by.as_str()))
        .collect();

    assert_eq!(
        changes,
        [
            ("example.co.id ditambahkan dari shop.example.co.id.", "Rani"),
            ("shop.example.co.id ditambahkan.", "Rani")
        ]
    );

    Ok(())
}

#[laravel::test]
async fn subdomains_share_an_existing_domain(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;

    for hostname in ["a-b.example.com", "a.b.example.com", "*.example.com"] {
        app.post("/subdomains")
            .acting_as(&user)
            .json(subdomain(hostname))
            .await
            .assert_redirect()
            .assert_valid(&[]);
    }

    let slugs: Vec<String> = domain
        .subdomains()
        .order_by(Subdomain::id)
        .pluck(Subdomain::slug)
        .await?;

    assert_eq!(slugs, ["a-b-example-com", "a-b-example-com-2", "wildcard-example-com"]);
    app.assert_database_count("domains", 1).await;

    Ok(())
}

#[laravel::test]
async fn invalid_subdomains_are_rejected(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    create!(Subdomain::factory() { hostname: "taken.example.com" }).await?;

    for hostname in [
        "",
        "https://shop.example.com/",
        "192.0.2.10",
        "co.id",
        "TAKEN.example.com",
    ] {
        app.post("/subdomains")
            .acting_as(&user)
            .json(subdomain(hostname))
            .await
            .assert_invalid(&["hostname"]);
    }

    app.post("/subdomains")
        .acting_as(&user)
        .json(json!({ "hostname": "shop.example.com", "details": { "lifecycle": "moon" } }))
        .await
        .assert_invalid(&["details.lifecycle"]);

    app.assert_database_count("subdomains", 1).await;
    app.assert_database_empty("domains").await;

    Ok(())
}

#[laravel::test]
async fn renaming_a_subdomain_moves_it_to_the_matching_domain(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let subdomain = create!(Subdomain::factory() { hostname: "app.example.com", domain: &domain }).await?;

    app.put(format!("/subdomains/{}", subdomain.id))
        .acting_as(&user)
        .json(json!({
            "hostname": "app.example.net",
            "details": { "lifecycle": "deprecated", "notes": "Pindah." },
        }))
        .await
        .assert_redirect()
        .assert_valid(&[]);

    let updated = Subdomain::query()
        .with(Subdomain::domain)
        .find_or_fail(subdomain.id)
        .await?;

    assert_eq!(updated.lifecycle, Lifecycle::Deprecated);
    assert_eq!(updated.notes, "Pindah.");
    assert_eq!(
        updated.domain.as_ref().map(|domain| domain.name.as_str()),
        Some("example.net")
    );

    let change = Change::query().latest(Change::id).first_or_fail().await?;

    assert_eq!(change.action, ChangeAction::Update);
    assert_eq!(change.summary, "app.example.com diganti menjadi app.example.net.");

    Ok(())
}

#[laravel::test]
async fn a_subdomain_in_use_is_deleted_after_a_second_confirmation_and_can_be_restored(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let subdomain = create!(Subdomain::factory() { hostname: "app.example.com" }).await?;
    let record = create!(DnsRecord {
        subdomain: &subdomain,
        record_type: "A",
        target: "192.0.2.10",
    })
    .await?;
    let project = Project::factory().create().await?;
    relate(&subdomain, RelationType::BelongsToProject, &project).await?;
    relate(&record, RelationType::BelongsToProject, &project).await?;
    FieldMeta::mark(&record, "dns", "proxied", FieldState::NotApplicable).await?;

    app.delete(format!("/subdomains/{}", subdomain.id))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("usage", "Masih dipakai: 1 DNS record.")]);

    app.assert_model_exists(&subdomain).await;

    app.delete(format!("/subdomains/{}?force=1", subdomain.id))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    app.assert_model_missing(&subdomain).await;
    app.assert_model_missing(&record).await;
    app.assert_model_exists(&project).await;
    app.assert_database_empty("field_meta").await;
    app.assert_database_empty("relations").await;

    let deletion = Change::query().latest(Change::id).first_or_fail().await?;
    assert_eq!(deletion.summary, "app.example.com dihapus.");

    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    app.assert_model_exists(&subdomain).await;
    app.assert_model_exists(&record).await;
    app.assert_database_count("field_meta", 1).await;
    assert_eq!(Relation::query().count().await?, 2);

    app.post(format!("/changes/{}/restoration", deletion.id))
        .acting_as(&user)
        .await
        .assert_invalid(&["restoration"]);

    Ok(())
}
