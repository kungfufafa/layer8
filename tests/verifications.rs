use app::actions::{mark_checked, relate};
use app::graph::{Graph, Problem, ProblemCode, Severity};
use app::models::{
    Change, ChangeAction, DnsRecord, Domain, EntityKey, GraphSetting, LinkedAccount, Monitor, MonitorStatus, Provider,
    Relation, RelationType, Role, Subdomain, SubjectType, User,
};
use app::sources::Observation;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

#[laravel::test]
async fn an_editor_marks_an_item_as_checked(app: Application) -> laravel::Result<()> {
    let sari = create!(User::factory() {
        name: "Sari",
        role: Role::Editor
    })
    .await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    app.travel_to(at("2027-01-10T08:00:00Z"));

    app.post("/verifications")
        .acting_as(&sari)
        .json(json!({ "items": [{ "entity_type": "domain", "id": domain.id }] }))
        .await
        .assert_valid(&[]);

    let check = Change::query().latest(Change::id).first_or_fail().await?;
    assert_eq!(check.action, ChangeAction::Verify);
    assert_eq!(check.summary, "example.com sudah dicek.");
    assert_eq!(check.changed_by, "Sari");

    app.get("/domains")
        .acting_as(&sari)
        .await
        .assert_inertia()
        .equals("items.0.checked", json!({ "by": "Sari", "at": "2027-01-10T08:00:00Z" }));

    Ok(())
}

#[laravel::test]
async fn several_items_and_a_link_are_checked_at_once(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let registrar = create!(Provider::factory() { name: "Niagahoster" }).await?;
    let link = relate(&domain, RelationType::RegisteredAt, &registrar).await?;
    app.travel_to(at("2027-01-10T08:00:00Z"));

    let response = app
        .post("/verifications")
        .acting_as(&user)
        .json(json!({
            "items": [{ "entity_type": "domain", "id": domain.id }, { "entity_type": "provider", "id": registrar.id }],
            "relations": [link.id],
        }))
        .await;
    response.assert_valid(&[]);

    app.get("/changes")
        .acting_as(&user)
        .with_cookies_from(&response)
        .await
        .assert_inertia()
        .flash("toast.message", "3 item ditandai sudah dicek.");

    let link = Relation::find_or_fail(link.id).await?;
    assert_eq!(
        link.last_verified.map(|date| date.to_string()).as_deref(),
        Some("2027-01-10")
    );

    let check = Change::query().latest(Change::id).first_or_fail().await?;
    assert_eq!(check.subject_type, Some(SubjectType::Relation));
    assert_eq!(check.subject_name, "example.com → Niagahoster");
    assert_eq!(check.summary, "Hubungan example.com ke Niagahoster sudah dicek.");

    let graph = Graph::load().await?;
    assert_eq!(graph.checks.len(), 2);

    Ok(())
}

#[laravel::test]
async fn only_editors_mark_what_was_checked(app: Application) -> laravel::Result<()> {
    let viewer = create!(User::factory() { role: Role::Viewer }).await?;
    let editor = create!(User::factory() { role: Role::Editor }).await?;
    let domain = Domain::factory().create().await?;
    let input = json!({ "items": [{ "entity_type": "domain", "id": domain.id }] });

    app.post("/verifications")
        .acting_as(&viewer)
        .json(&input)
        .await
        .assert_forbidden();
    app.post("/verifications").json(&input).await.assert_status(401);
    app.assert_database_empty("change_history").await;

    app.post("/verifications")
        .acting_as(&editor)
        .json(json!({}))
        .await
        .assert_invalid_messages(&[("items", "Pilih yang sudah dicek.")]);
    app.post("/verifications")
        .acting_as(&editor)
        .json(json!({ "items": [{ "entity_type": "domain", "id": domain.id + 1 }] }))
        .await
        .assert_invalid_messages(&[("items", "Salah satu item sudah tidak ada.")]);
    app.assert_database_empty("change_history").await;

    Ok(())
}

#[laravel::test]
async fn nothing_is_stale_right_after_the_upgrade(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let domain = Domain::factory().create().await?;
    create!(Change {
        entity_type: EntityKey::from(&domain).entity_type,
        entity_id: domain.id,
        action: ChangeAction::Create,
        summary: "",
        changed_at: at("2024-01-01T08:00:00Z"),
    })
    .await?;

    assert!(stale(&domain).await?.is_none());

    app.travel_to(at("2027-04-01T08:00:00Z"));
    assert!(stale(&domain).await?.is_none());

    app.travel_to(at("2027-04-02T08:00:00Z"));
    let problem = stale(&domain).await?.expect("the domain is stale");
    assert_eq!(problem.severity, Severity::Info);
    assert_eq!(problem.values["since"], "2027-01-01");
    assert_eq!(problem.values["days"], 91);
    assert_eq!(problem.values["is_checked"], false);

    Ok(())
}

#[laravel::test]
async fn data_is_stale_from_its_last_check_or_else_its_last_change(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let domain = Domain::factory().create().await?;

    app.travel_to(at("2027-03-01T08:00:00Z"));
    Change::record(&domain, ChangeAction::Update, "").await?;

    app.travel_to(at("2027-05-30T08:00:00Z"));
    assert!(stale(&domain).await?.is_none());

    app.travel_to(at("2027-05-31T08:00:00Z"));
    assert_eq!(stale(&domain).await?.expect("stale").values["since"], "2027-03-01");

    mark_checked(&[EntityKey::from(&domain)], &[]).await?;
    assert!(stale(&domain).await?.is_none());

    app.travel_to(at("2027-08-30T08:00:00Z"));
    Change::record(&domain, ChangeAction::Update, "").await?;

    let problem = stale(&domain).await?.expect("the check is too old");
    assert_eq!(problem.values["since"], "2027-05-31");
    assert_eq!(problem.values["is_checked"], true);

    Ok(())
}

#[laravel::test]
async fn the_age_limit_is_a_setting(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let domain = Domain::factory().create().await?;
    let save = |days: i64| json!({ "domain_expiry_warn_days": 30, "restore_test_max_days": 90, "verification_max_days": days });

    app.put("/settings")
        .acting_as(&user)
        .json(save(0))
        .await
        .assert_invalid(&["verification_max_days"]);
    app.put("/settings")
        .acting_as(&user)
        .json(save(30))
        .await
        .assert_valid(&[]);

    app.travel_to(at("2027-02-01T08:00:00Z"));
    assert_eq!(stale(&domain).await?.expect("stale").values["days"], 31);

    app.get("/settings/edit")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("verification_max_days", 30);

    Ok(())
}

#[laravel::test]
async fn what_a_monitor_or_a_sync_confirms_does_not_go_stale(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2027-01-01T08:00:00Z"));
    started_on("2027-01-01").await?;
    let website = create!(Subdomain::factory() { hostname: "www.example.com" }).await?;
    create!(DnsRecord {
        subdomain: &website,
        record_type: "A",
        target: "192.0.2.10"
    })
    .await?;
    let mut monitor = create!(Monitor {
        subdomain_id: website.id,
        status: MonitorStatus::Up,
    })
    .await?;
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    let observation: Observation = serde_json::from_value(json!({
        "domains": [{ "name": "example.com", "is_registered": true, "expires_on": null, "nameservers": [], "records": null }],
    }))?;
    create!(LinkedAccount::factory() {
        observation,
        synced_at: laravel::now().timestamp(),
    })
    .await?;

    app.travel_to(at("2027-12-01T08:00:00Z"));
    assert!(stale(&website).await?.is_none());
    assert!(stale(&domain).await?.is_none());

    update!(monitor {
        status: MonitorStatus::Down
    })
    .await?;
    assert!(stale(&website).await?.is_some());

    Ok(())
}

async fn stale(entity: impl Into<EntityKey>) -> laravel::Result<Option<Problem>> {
    let entity = entity.into();
    let graph = Graph::load().await?;

    Ok(graph
        .problems(&graph.paths())
        .into_iter()
        .find(|problem| problem.code == ProblemCode::DataStale && problem.entity == entity))
}

async fn started_on(date: &str) -> laravel::Result<()> {
    GraphSetting::update_or_create(
        GraphSetting::key.eq("verification_started_on"),
        create!(GraphSetting { value: date, .. }),
    )
    .await?;

    Ok(())
}

fn at(moment: &str) -> Timestamp {
    moment.parse().expect("the moment is valid")
}
