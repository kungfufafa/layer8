use app::actions::{delete_entity, record_edit};
use app::graph::Graph;
use app::models::{
    App, Change, ChangeAction, ComputeCategory, ComputeNode, Deployment, Domain, EntityKey, Environment, Ip, Provider,
    Subdomain, Subscription, User,
};
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;

#[laravel::test]
async fn rolling_back_an_edit_puts_back_only_what_it_changed(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let old = create!(Provider::factory() { name: "Niagahoster" }).await?;
    let new = create!(Provider::factory() { name: "Cloudflare" }).await?;
    let node = server("vm-1").await?;
    let url = format!("/compute-nodes/{}", node.id);
    let save = async |form: Value| {
        app.put(&url).acting_as(&user).json(form).await.assert_valid(&[]);
    };

    save(server_form("vm-1", &old, "192.0.2.10", "Jakarta")).await;
    save(server_form("vm-2", &new, "192.0.2.11", "Jakarta")).await;
    let edit = latest().await?;

    assert_eq!(
        json!(edit.fields()),
        json!([
            { "field": "attributes.recorded_public_ip", "before": "192.0.2.10", "after": "192.0.2.11" },
            { "field": "name", "before": "vm-1", "after": "vm-2" },
            { "field": "provider_id",
              "before": { "entity_type": "provider", "id": old.id, "label": "Niagahoster" },
              "after": { "entity_type": "provider", "id": new.id, "label": "Cloudflare" } },
        ])
    );

    save(server_form("vm-2", &new, "192.0.2.11", "Bandung")).await;
    restore(&app, &user, &edit).await.assert_valid(&[]);

    let rolled_back = ComputeNode::find_or_fail(node.id).await?;
    assert_eq!(rolled_back.name, "vm-1");
    assert_eq!(rolled_back.provider_id, Some(old.id));
    assert_eq!(rolled_back.attributes["recorded_public_ip"], "192.0.2.10");
    assert_eq!(rolled_back.location.as_deref(), Some("Bandung"));

    let revert = latest().await?;
    assert_eq!(revert.action, ChangeAction::Revert);
    assert_eq!(revert.summary, "Perubahan pada vm-1 dibatalkan.");
    app.get("/changes")
        .acting_as(&user)
        .await
        .assert_inertia()
        .satisfies("restorable", |ids: Vec<u64>| {
            ids.contains(&revert.id) && !ids.contains(&edit.id)
        });

    restore(&app, &user, &revert).await.assert_valid(&[]);
    assert_eq!(ComputeNode::find_or_fail(node.id).await?.name, "vm-2");

    restore(&app, &user, &edit)
        .await
        .assert_invalid_messages(&[("restoration", "Ini sudah tidak bisa dikembalikan.")]);

    Ok(())
}

#[laravel::test]
async fn an_edit_is_not_rolled_back_over_a_newer_one(app: Application) -> laravel::Result<()> {
    let budi = create!(User::factory() { name: "Budi" }).await?;
    let sari = create!(User::factory() { name: "Sari" }).await?;
    let provider = Provider::factory().create().await?;
    let node = server("vm-1").await?;
    let url = format!("/compute-nodes/{}", node.id);

    for (user, name) in [(&budi, "vm-1"), (&budi, "vm-2")] {
        let form = server_form(name, &provider, "192.0.2.10", "Jakarta");
        app.put(&url).acting_as(user).json(form).await.assert_valid(&[]);
    }
    let edit = latest().await?;
    let form = server_form("vm-3", &provider, "192.0.2.10", "Jakarta");
    app.put(&url).acting_as(&sari).json(form).await.assert_valid(&[]);

    restore(&app, &budi, &edit)
        .await
        .assert_invalid_messages(&[("name", "Sudah diubah lagi oleh Sari.")]);

    assert_eq!(ComputeNode::find_or_fail(node.id).await?.name, "vm-3");
    assert_eq!(Change::find_or_fail(edit.id).await?.restored_at, None);

    Ok(())
}

#[laravel::test]
async fn an_edit_is_not_rolled_back_to_what_is_gone(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let old = create!(Provider::factory() { name: "Niagahoster" }).await?;
    let new = create!(Provider::factory() { name: "Cloudflare" }).await?;
    let node = server("vm-1").await?;
    let url = format!("/compute-nodes/{}", node.id);

    for provider in [&old, &new] {
        let form = server_form("vm-1", provider, "192.0.2.10", "Jakarta");
        app.put(&url).acting_as(&user).json(form).await.assert_valid(&[]);
    }
    let edit = latest().await?;
    delete_entity(&old, true).await?;

    restore(&app, &user, &edit)
        .await
        .assert_invalid_messages(&[("provider_id", "Niagahoster sudah tidak ada.")]);

    assert_eq!(ComputeNode::find_or_fail(node.id).await?.provider_id, Some(new.id));

    Ok(())
}

#[laravel::test]
async fn an_edit_is_not_rolled_back_onto_what_another_item_took_since(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    let domain = create!(Domain::factory() { name: "old.example" }).await?;
    let renamed = edit(&domain, async |mut domain: Domain| {
        update!(domain { name: "new.example" }).await
    })
    .await?;
    create!(Domain::factory() { name: "old.example" }).await?;
    restore(&app, &user, &renamed)
        .await
        .assert_invalid_messages(&[("name", "Sudah dipakai oleh old.example.")]);
    assert_eq!(Domain::find_or_fail(domain.id).await?.name, "new.example");

    let subdomain = create!(Subdomain::factory() { hostname: "www.example.com" }).await?;
    let renamed = edit(&subdomain, async |mut subdomain: Subdomain| {
        update!(subdomain {
            hostname: "web.example.com"
        })
        .await
    })
    .await?;
    create!(Subdomain::factory() { hostname: "www.example.com" }).await?;
    restore(&app, &user, &renamed)
        .await
        .assert_invalid_messages(&[("hostname", "Sudah dipakai oleh www.example.com.")]);

    let ip = create!(Ip { address: "192.0.2.10" }).await?;
    let moved = edit(&ip, async |mut ip: Ip| update!(ip { address: "192.0.2.11" }).await).await?;
    create!(Ip { address: "192.0.2.10" }).await?;
    restore(&app, &user, &moved)
        .await
        .assert_invalid_messages(&[("restoration", "192.0.2.10 sudah tercatat.")]);
    assert_eq!(Ip::find_or_fail(ip.id).await?.address, "192.0.2.11");

    let environment = create!(Environment::factory() { name: "Staging" }).await?;
    let renamed = edit(&environment, async |mut environment: Environment| {
        update!(environment { name: "Testing" }).await
    })
    .await?;
    create!(Environment::factory() { name: "Staging" }).await?;
    restore(&app, &user, &renamed)
        .await
        .assert_invalid_messages(&[("name", "Sudah dipakai oleh Staging.")]);

    let shop = create!(App {
        service_name: "shop.example.com"
    })
    .await?;
    let deployment = create!(Deployment::factory() {
        app: &shop,
        environment: &environment,
        location: "Jakarta"
    })
    .await?;
    let moved = edit(&deployment, async |mut deployment: Deployment| {
        update!(deployment { location: "Bandung" }).await
    })
    .await?;
    let other = create!(Deployment::factory() {
        app: &shop,
        environment: &environment,
        location: "Jakarta"
    })
    .await?;
    let name = Graph::load().await?.label(EntityKey::from(&other));
    restore(&app, &user, &moved)
        .await
        .assert_invalid_messages(&[("location", format!("Sudah dipakai oleh {name}.").as_str())]);
    assert_eq!(
        Deployment::find_or_fail(deployment.id).await?.location.as_deref(),
        Some("Bandung")
    );

    Ok(())
}

#[laravel::test]
async fn rolling_back_the_registrar_puts_the_subscription_back_too(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let old = create!(Provider::factory() { name: "Niagahoster" }).await?;
    let new = create!(Provider::factory() { name: "Cloudflare" }).await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let url = format!("/domains/{}", domain.id);
    let form = |provider: &Provider| {
        json!({
            "name": "example.com",
            "renewal": { "expires_on": "2027-06-30", "auto_renew": false },
            "details": { "lifecycle": "active", "links": [
                { "rel_type": "registered_at", "targets": [{ "entity_type": "provider", "id": provider.id }] },
            ] },
        })
    };

    app.put(&url).acting_as(&user).json(form(&old)).await.assert_valid(&[]);
    app.put(&url).acting_as(&user).json(form(&new)).await.assert_valid(&[]);
    let subscription = Subscription::query().first_or_fail().await?;
    assert_eq!(subscription.provider_id, Some(new.id));

    restore(&app, &user, &latest().await?).await.assert_valid(&[]);

    assert_eq!(
        Subscription::find_or_fail(subscription.id).await?.provider_id,
        Some(old.id)
    );

    Ok(())
}

#[laravel::test]
async fn an_edit_is_rolled_back_once(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let node = server("vm-1").await?;
    let renamed = edit(&node, async |mut node: ComputeNode| {
        update!(node { name: "vm-2" }).await
    })
    .await?;

    restore(&app, &user, &renamed).await.assert_valid(&[]);
    restore(&app, &user, &renamed)
        .await
        .assert_invalid_messages(&[("restoration", "Ini sudah tidak bisa dikembalikan.")]);

    let reverts = Change::query()
        .filter(Change::action.eq(ChangeAction::Revert))
        .count()
        .await?;
    assert_eq!(reverts, 1);

    Ok(())
}

async fn edit<M>(model: &M, change: impl AsyncFnOnce(M) -> laravel::Result<()>) -> laravel::Result<Change>
where
    M: Clone,
    for<'a> EntityKey: From<&'a M>,
{
    let model = model.clone();

    record_edit(
        EntityKey::from(&model),
        ChangeAction::Update,
        change(model),
        |_, name| format!("{name} diubah."),
    )
    .await?
    .ok_or_else(|| laravel::Error::msg("the edit changed nothing"))
}

async fn latest() -> laravel::Result<Change> {
    Change::query().latest(Change::id).first_or_fail().await
}

async fn restore(app: &Application, user: &User, change: &Change) -> TestResponse {
    app.post(format!("/changes/{}/restoration", change.id))
        .acting_as(user)
        .await
}

async fn server(name: &str) -> laravel::Result<ComputeNode> {
    create!(ComputeNode {
        name,
        category: ComputeCategory::Host
    })
    .await
}

fn server_form(name: &str, provider: &Provider, ip: &str, location: &str) -> Value {
    json!({
        "name": name,
        "category": "host",
        "provider_id": provider.id,
        "recorded_public_ip": ip,
        "location": location,
        "details": { "lifecycle": "active" },
    })
}
