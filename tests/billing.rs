use app::actions::relate;
use app::graph::{ExpiryBucket, Graph};
use app::models::{
    App, BillingCycle, Client, Deployment, Domain, EntityKey, EntityType, FieldMeta, FieldState, Project, RelationType,
    ServiceKind, Subscription, User,
};
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use serde_json::Value;

#[laravel::test]
async fn prices_are_compared_per_month(_app: Application) -> laravel::Result<()> {
    for (billing_cycle, monthly) in [
        (BillingCycle::Monthly, Some("360000")),
        (BillingCycle::Quarterly, Some("120000")),
        (BillingCycle::Yearly, Some("30000")),
        (BillingCycle::MultiYear, Some("10000")),
        (BillingCycle::Free, Some("0")),
        (BillingCycle::UsageBased, Some("360000")),
        (BillingCycle::OneTime, None),
    ] {
        let subscription = create!(Subscription {
            service_kind: ServiceKind::Vps,
            plan_name: "VPS",
            billing_cycle,
            cycle_months: 36u16,
            price: Decimal::from(360_000),
        })
        .await?;

        assert_eq!(
            subscription.monthly_price(),
            monthly.map(|price| price.parse().expect("the price is a number")),
            "{billing_cycle:?}"
        );
    }

    Ok(())
}

#[laravel::test]
async fn a_shared_subscription_is_split_between_its_projects(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let [first, second] = [Project::factory().create().await?, Project::factory().create().await?];
    let subscription = create!(Subscription {
        service_kind: ServiceKind::Vps,
        plan_name: "VPS",
        currency: "IDR",
        billing_cycle: BillingCycle::Monthly,
        price: Decimal::from(200_000),
    })
    .await?;

    for project in [&first, &second] {
        relate(&subscription, RelationType::BelongsToProject, project).await?;
    }

    let graph = Graph::load().await?;
    assert!(graph.billing(&subscription).needs_split);
    assert_eq!(graph.project_cost(first.id).monthly["IDR"], Decimal::from(100_000));

    let split = |shares: [Option<u32>; 2]| {
        json!({
            "service_kind": "vps",
            "plan_name": "VPS",
            "currency": "IDR",
            "billing_cycle": "monthly",
            "price": "200000",
            "details": { "lifecycle": "active", "links": [{
                "rel_type": "belongs_to_project",
                "targets": [
                    { "entity_type": "project", "id": first.id, "share_pct": shares[0] },
                    { "entity_type": "project", "id": second.id, "share_pct": shares[1] },
                ],
            }] },
        })
    };

    for shares in [[Some(70), None], [Some(70), Some(40)]] {
        app.put(format!("/subscriptions/{}", subscription.id))
            .json(split(shares))
            .acting_as(&user)
            .await
            .assert_invalid(&["share_pct"]);
    }

    app.put(format!("/subscriptions/{}", subscription.id))
        .json(split([Some(75), Some(25)]))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let graph = Graph::load().await?;
    assert!(!graph.billing(&subscription).needs_split);
    assert_eq!(graph.project_cost(first.id).monthly["IDR"], Decimal::from(150_000));

    Ok(())
}

#[laravel::test]
async fn the_parts_of_a_shared_bill_add_up_to_all_of_it(app: Application) -> laravel::Result<()> {
    let client = Client::factory().create().await?;
    let subscription = create!(Subscription {
        service_kind: ServiceKind::CloudAccount,
        plan_name: "Azure",
        currency: "USD",
        billing_cycle: BillingCycle::Monthly,
        price: Decimal::from(21_500),
    })
    .await?;

    for _ in 0..3 {
        let project = create!(Project::factory() { client: &client }).await?;
        relate(&subscription, RelationType::BelongsToProject, &project).await?;
    }

    let graph = Graph::load().await?;
    assert_eq!(graph.client_cost(client.id).monthly["USD"], Decimal::from(21_500));

    let total: f64 = costs(&app).await?.iter().map(dollars).sum();
    assert_eq!(format!("{total:.2}"), "21500.00");

    Ok(())
}

/// The costs per project, as the page with renewals gets them.
async fn costs(app: &Application) -> laravel::Result<Vec<Value>> {
    let user = User::factory().create().await?;
    let page = app.get("/renewals").acting_as(&user).await.assert_ok().assert_inertia();

    Ok(page
        .prop("costs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

fn dollars(costs: &Value) -> f64 {
    let amount = costs["cost"]["monthly"]["USD"].as_str().unwrap_or("0");

    amount.parse().expect("the amount is a number")
}

#[laravel::test]
async fn a_bill_is_never_left_out_without_a_word(app: Application) -> laravel::Result<()> {
    let project = Project::factory().create().await?;
    let price = |price: u32| Some(Decimal::from(price));
    let mut unknown = Vec::new();

    for (plan_name, billing_cycle, price, is_unknown) in [
        ("AWS", Some(BillingCycle::UsageBased), price(1_000), false),
        ("Google Cloud", Some(BillingCycle::UsageBased), None, true),
        ("VPS", None, price(10), true),
        ("Setup", Some(BillingCycle::OneTime), price(500), false),
        ("Trial", Some(BillingCycle::Free), None, false),
        ("Sponsored", Some(BillingCycle::Monthly), None, false),
    ] {
        let subscription = create!(Subscription {
            service_kind: ServiceKind::CloudAccount,
            plan_name,
            currency: "USD",
            billing_cycle,
            price,
        })
        .await?;
        relate(&subscription, RelationType::BelongsToProject, &project).await?;

        if plan_name == "Sponsored" {
            FieldMeta::mark(&subscription, "general", "price", FieldState::NotApplicable).await?;
        }
        if is_unknown {
            unknown.push(subscription.id);
        }
    }

    // Nobody said who this one is for...
    create!(Subscription {
        service_kind: ServiceKind::License,
        plan_name: "Office",
        currency: "USD",
        billing_cycle: BillingCycle::Monthly,
        price: Decimal::from(99),
    })
    .await?;

    let costs = costs(&app).await?;
    let found: Vec<_> = costs
        .iter()
        .map(|costs| (&costs["project_id"], dollars(costs), &costs["cost"]["unpriced"]))
        .collect();

    assert_eq!(
        found,
        [
            (&json!(project.id), 1_000.0, &json!(unknown)),
            (&Value::Null, 99.0, &json!([])),
        ]
    );

    Ok(())
}

#[laravel::test]
async fn projects_are_inherited_until_an_item_has_its_own(_app: Application) -> laravel::Result<()> {
    let [inherited, own] = [Project::factory().create().await?, Project::factory().create().await?];
    let app = App::factory().create().await?;
    let deployment = create!(Deployment::factory() { app: &app }).await?;
    relate(&app, RelationType::BelongsToProject, &inherited).await?;

    let projects = Graph::load().await?.effective_projects(&deployment);
    assert!(projects.inherited);
    assert_eq!(projects.ids.into_iter().collect::<Vec<_>>(), [inherited.id]);

    relate(&deployment, RelationType::BelongsToProject, &own).await?;

    let projects = Graph::load().await?.effective_projects(&deployment);
    assert!(!projects.inherited);
    assert_eq!(projects.ids.into_iter().collect::<Vec<_>>(), [own.id]);

    Ok(())
}

#[laravel::test]
async fn a_domain_knows_where_it_is_renewed(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.post("/domains")
        .json(json!({
            "name": "example.com",
            "renewal": {
                "starts_on": "2019-06-30",
                "expires_on": "2027-06-30",
                "renewal_url": "panel.example.com/domains",
                "price": "250000",
            },
            "details": { "lifecycle": "active" },
        }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let graph = Graph::load().await?;
    let domain = Domain::query().first_or_fail().await?;
    let care = graph.domain_care(&domain);

    assert_eq!(care.renewal_url.as_deref(), Some("https://panel.example.com/domains"));
    assert_eq!(
        care.registered_on.map(|date| date.to_string()).as_deref(),
        Some("2019-06-30")
    );
    assert_eq!(
        care.expires_on.map(|date| date.to_string()).as_deref(),
        Some("2027-06-30")
    );

    let subscription = Subscription::query().first_or_fail().await?;
    assert_ne!(graph.billing(&subscription).bucket, ExpiryBucket::Unknown);
    assert_eq!(
        graph.related(&subscription, RelationType::Covers).collect::<Vec<_>>(),
        [EntityType::Domain.key(domain.id)]
    );

    app.get("/renewals")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Renewals/Index")
        .has_count("subscriptions", 1);

    Ok(())
}

#[laravel::test]
async fn items_can_be_moved_to_a_project_together(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let [old, new] = [Project::factory().create().await?, Project::factory().create().await?];
    let domains = [
        Domain::factory().create().await?,
        Domain::factory().create().await?,
        Domain::factory().create().await?,
    ];
    let keys = |domains: &[Domain]| -> Vec<_> { domains.iter().map(EntityKey::from).collect() };
    relate(&domains[0], RelationType::BelongsToProject, &old).await?;
    relate(&domains[2], RelationType::BelongsToProject, &old).await?;

    app.post("/project-assignments")
        .json(json!({ "project_id": new.id, "entities": keys(&domains[..2]) }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let graph = Graph::load().await?;
    assert_eq!(graph.direct_projects(&domains[0]), [new.id].into());
    assert_eq!(graph.direct_projects(&domains[1]), [new.id].into());
    assert_eq!(graph.direct_projects(&domains[2]), [old.id].into());

    app.post("/project-assignments")
        .json(json!({ "project_id": new.id, "entities": [EntityKey::from(&domains[2]), EntityType::Team.key(1)] }))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("relation", "tidak bisa dihubungkan")]);

    let graph = Graph::load().await?;
    assert_eq!(graph.direct_projects(&domains[2]), [old.id].into());

    Ok(())
}

#[laravel::test]
async fn a_subscription_can_expire_without_a_known_start(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    for (starts_on, is_valid) in [
        (None, true),
        (Some("2026-01-01"), true),
        (Some("2027-06-30"), true),
        (Some("2027-07-01"), false),
    ] {
        let response = app
            .post("/subscriptions")
            .json(json!({
                "service_kind": "vps",
                "plan_name": "VPS",
                "currency": "IDR",
                "starts_on": starts_on,
                "expires_on": "2027-06-30",
                "details": { "lifecycle": "active" },
            }))
            .acting_as(&user)
            .await;

        if is_valid {
            response.assert_valid(&[]);
        } else {
            response.assert_invalid(&["expires_on"]);
        }
    }

    Ok(())
}
