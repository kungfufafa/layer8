use std::collections::HashMap;

use app::actions::{delete_entity, relate};
use app::graph::Graph;
use app::models::{
    App, Client, ComputeCategory, ComputeNode, DataStore, Deployment, Domain, EntityType, Environment, FieldMeta,
    FieldState, Hop, HopCategory, HopListener, OnDelete, Provider, Relation, RelationType, StackTemplate, Subscription,
    Team, User,
};
use app::seeders;
use app::support::urls;
use app::support::zones::registrable_domain;
use laravel::db::{self, schema::ReferentialAction};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::Value;

#[laravel::test]
async fn every_kind_of_entity_can_be_added_changed_and_deleted(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let mut ids: HashMap<&str, u64> = HashMap::new();

    // Each entry may point at the ones before it, by the path they were added to...
    let entries: [(&str, &str, Value, &str, &str); 24] = [
        ("clients", "clients", json!({ "name": "Klien" }), "name", "Klien A"),
        (
            "projects",
            "projects",
            json!({ "name": "Portal", "client_id": "clients" }),
            "name",
            "Portal A",
        ),
        ("teams", "teams", json!({ "name": "Platform" }), "name", "Infra"),
        (
            "people",
            "people",
            json!({ "name": "Rani", "active": true }),
            "name",
            "Rani A",
        ),
        (
            "providers",
            "provider_accounts",
            json!({ "name": "Cloud", "kinds": ["cloud", "isp"], "manage_url": "https://user:pw@panel.example.com/#top" }),
            "name",
            "Cloud A",
        ),
        (
            "domains",
            "domains",
            json!({ "name": "example.com", "renewal": { "expires_on": "2027-06-30", "price": "250000" } }),
            "name",
            "example.net",
        ),
        (
            "subdomains",
            "subdomains",
            json!({ "hostname": "www.example.org" }),
            "hostname",
            "app.example.org",
        ),
        (
            "dns-records",
            "dns_records",
            json!({ "subdomain_id": "subdomains", "record_type": "a", "target": "192.0.2.10" }),
            "target",
            "192.0.2.11",
        ),
        (
            "networks",
            "networks",
            json!({ "name": "LAN", "cidr": "10.0.0.0/24", "gateway": "10.0.0.1" }),
            "name",
            "LAN A",
        ),
        (
            "ips",
            "ips",
            json!({ "address": "10.0.0.5", "network_id": "networks", "exposure": "internal" }),
            "address",
            "10.0.0.6",
        ),
        (
            "environments",
            "environments",
            json!({ "name": "Production", "class": "prod" }),
            "name",
            "Produksi",
        ),
        (
            "compute-nodes",
            "compute_nodes",
            json!({ "name": "vm-1", "category": "host", "recorded_public_ip": "192.0.2.10" }),
            "name",
            "vm-2",
        ),
        (
            "apps",
            "apps",
            json!({ "service_name": "www.example.org", "tier": 1 }),
            "service_name",
            "app.example.org",
        ),
        (
            "deployments",
            "deployments",
            json!({ "app_id": "apps", "environment_id": "environments" }),
            "location",
            "Jakarta",
        ),
        (
            "workloads",
            "workloads",
            json!({ "deployment_id": "deployments", "role": "web", "listen_port": 8080 }),
            "role",
            "worker",
        ),
        (
            "hops",
            "hops",
            json!({ "name": "proxy", "category": "proxy", "tls_mode": "terminate" }),
            "name",
            "proxy-1",
        ),
        (
            "hop-listeners",
            "hop_listeners",
            json!({ "hop_id": "hops", "ip_id": "ips", "port": 443, "protocol": "tcp" }),
            "protocol",
            "udp",
        ),
        (
            "hop-rules",
            "hop_rules",
            json!({ "listener_id": "hop-listeners", "target_workload_id": "workloads", "target_port": 8080 }),
            "match_host",
            "*.example.org",
        ),
        (
            "certificates",
            "certificates",
            json!({ "listener_id": "hop-listeners", "hostnames": "example.org" }),
            "hostnames",
            "*.example.org",
        ),
        (
            "data-stores",
            "data_stores",
            json!({ "name": "postgres", "kind": "postgresql" }),
            "name",
            "postgres-1",
        ),
        (
            "data-resources",
            "data_resources",
            json!({ "store_id": "data-stores", "name": "portal", "kind": "database" }),
            "name",
            "portal-1",
        ),
        (
            "external-services",
            "external_services",
            json!({ "name": "Pay" }),
            "name",
            "Pay A",
        ),
        (
            "policies",
            "policies",
            json!({ "name": "SSH", "category": "firewall" }),
            "name",
            "SSH A",
        ),
        (
            "subscriptions",
            "subscriptions",
            json!({ "service_kind": "vps", "plan_name": "VPS", "currency": "idr", "billing_cycle": "monthly" }),
            "plan_name",
            "VPS A",
        ),
    ];

    for (path, table, input, field, changed) in &entries {
        let mut input = input.clone();

        for value in input.as_object_mut().expect("the input is an object").values_mut() {
            if let Some(&id) = value.as_str().and_then(|value| ids.get(value)) {
                *value = json!(id);
            }
        }

        input["details"] = json!({ "lifecycle": "active" });

        if *path == "domains" {
            input["renewal"]["auto_renew"] = json!(true);
        }

        app.post(format!("/{path}"))
            .acting_as(&user)
            .json(input.clone())
            .await
            .assert_redirect()
            .assert_valid(&[]);

        let id: u64 = db::table(*table)
            .order_by(db::col("id").desc())
            .value("id")
            .await?
            .unwrap_or_default();
        ids.insert(path, id);

        input[field] = json!(changed);
        input["details"] = json!({ "lifecycle": "deprecated", "notes": "Dicek.", "not_applicable": ["owner"] });

        app.put(format!("/{path}/{id}"))
            .acting_as(&user)
            .json(input)
            .await
            .assert_redirect()
            .assert_valid(&[]);

        app.assert_database_has(
            table,
            json!({ "id": id, *field: changed, "lifecycle": "deprecated", "notes": "Dicek." }),
        )
        .await;

        app.get(format!("/{path}"))
            .acting_as(&user)
            .await
            .assert_ok()
            .assert_inertia()
            .component("Inventory/Index");

        app.assert_database_has(
            "field_meta",
            json!({ "entity_id": id, "field_name": "owner", "state": "not_applicable" }),
        )
        .await;
    }

    app.assert_database_has(
        "provider_accounts",
        json!({ "kind": "cloud", "kinds": "cloud,isp", "manage_url": "https://panel.example.com" }),
    )
    .await;

    for (path, table, ..) in entries.iter().rev() {
        let id = ids[path];

        app.delete(format!("/{path}/{id}?force=1"))
            .acting_as(&user)
            .await
            .assert_redirect()
            .assert_valid(&[]);

        app.assert_database_missing(table, json!({ "id": id })).await;
    }

    app.assert_database_empty("field_meta").await;
    app.assert_database_empty("relations").await;

    Ok(())
}

#[laravel::test]
async fn saving_replaces_the_links_of_an_entity(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let [old, new] = [Provider::factory().create().await?, Provider::factory().create().await?];
    let domain = create!(Domain::factory() { name: "example.com" }).await?;
    relate(&domain, RelationType::RegisteredAt, &old).await?;
    relate(&domain, RelationType::HostedAt, &old).await?;

    app.put(format!("/domains/{}", domain.id))
        .acting_as(&user)
        .json(json!({
            "name": "example.com",
            "renewal": { "expires_on": "2027-06-30" },
            "details": {
                "lifecycle": "active",
                "links": [
                    { "rel_type": "registered_at", "targets": [{ "entity_type": "provider", "id": new.id }] },
                    { "rel_type": "hosted_at", "targets": [] },
                    { "rel_type": "dns_hosted_at", "targets": [
                        { "entity_type": "provider", "id": new.id, "dns_url": "https://dns.example.com/zone/" },
                    ] },
                ],
            },
        }))
        .await
        .assert_valid(&[]);

    let relations = Relation::query()
        .filter(Relation::from_type.eq(EntityType::Domain))
        .order_by(Relation::id)
        .get()
        .await?;
    let relations: Vec<_> = relations
        .iter()
        .map(|relation| (relation.rel_type, relation.to_id, relation.fields.clone()))
        .collect();

    assert_eq!(
        relations,
        [
            (RelationType::RegisteredAt, new.id, json!({})),
            (
                RelationType::DnsHostedAt,
                new.id,
                json!({ "dns_url": "https://dns.example.com/zone" })
            ),
        ]
    );

    let subscription = Subscription::query().first_or_fail().await?;
    assert_eq!(subscription.provider_id, Some(new.id));
    assert_eq!(subscription.plan_name, "Domain example.com");

    Ok(())
}

#[laravel::test]
async fn saving_goes_back_to_the_page_behind_an_https_proxy(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let page = "https://layer8.example.com/teams?item=1&edit";

    app.post("/teams")
        .json(json!({ "name": "Platform", "details": { "lifecycle": "active" } }))
        .with_ip([127, 0, 0, 1])
        .header("host", "layer8.example.com")
        .header("x-forwarded-proto", "https")
        .header("referer", page)
        .acting_as(&user)
        .await
        .assert_redirect_to(page);

    Ok(())
}

#[laravel::test]
async fn two_apps_can_share_the_longest_name(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let input = json!({ "service_name": "a".repeat(255), "details": { "lifecycle": "active" } });

    for _ in 0..2 {
        app.post("/apps").json(&input).acting_as(&user).await.assert_valid(&[]);
    }

    app.assert_database_count("apps", 2).await;

    Ok(())
}

#[laravel::test]
async fn an_app_can_scale_and_a_database_can_follow_another_one(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let deployment = Deployment::factory().create().await?;
    let primary = create!(DataStore { name: "primary" }).await?;
    let server = create!(ComputeNode {
        name: "db-1",
        category: ComputeCategory::Host
    })
    .await?;

    app.post("/workloads")
        .acting_as(&user)
        .json(json!({
            "deployment_id": deployment.id,
            "role": "web",
            "instance_count": 60,
            "min_instances": 20,
            "max_instances": 200,
            "details": { "lifecycle": "active", "links": [] },
        }))
        .await
        .assert_valid(&[]);
    app.assert_database_has("workloads", json!({ "min_instances": 20, "max_instances": 200 }))
        .await;

    app.post("/data-stores")
        .acting_as(&user)
        .json(json!({
            "name": "replica",
            "details": {
                "lifecycle": "active",
                "links": [
                    { "rel_type": "runs_on", "targets": [{ "entity_type": "compute_node", "id": server.id }] },
                    { "rel_type": "replica_of", "targets": [{ "entity_type": "data_store", "id": primary.id }] },
                ],
            },
        }))
        .await
        .assert_valid(&[]);

    let graph = Graph::load().await?;
    let replica = DataStore::query()
        .filter(DataStore::name.eq("replica"))
        .first_or_fail()
        .await?;

    assert_eq!(
        graph.related(&replica, RelationType::ReplicaOf).collect::<Vec<_>>(),
        [(&primary).into()]
    );
    assert_eq!(
        graph.related(&replica, RelationType::RunsOn).collect::<Vec<_>>(),
        [(&server).into()]
    );

    Ok(())
}

#[laravel::test]
async fn wrong_input_is_rejected_with_a_message_on_its_field(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let deployment = Deployment::factory().create().await?;

    for (path, input, field) in [
        ("domains", json!({ "name": "app.example.com", "renewal": {} }), "name"),
        ("domains", json!({ "name": "exa mple.com", "renewal": {} }), "name"),
        ("domains", json!({ "name": "example.com.", "renewal": {} }), "name"),
        ("domains", json!({ "name": "-example.com", "renewal": {} }), "name"),
        ("domains", json!({ "name": "example.com/path", "renewal": {} }), "name"),
        (
            "domains",
            json!({ "name": "contoh-ünicode.com", "renewal": {} }),
            "name",
        ),
        ("networks", json!({ "name": "LAN", "cidr": "10.0.0.0/99" }), "cidr"),
        (
            "workloads",
            json!({ "deployment_id": deployment.id, "role": "web", "min_instances": 20, "max_instances": 5 }),
            "max_instances",
        ),
        ("ips", json!({ "address": "10.0.0" }), "address"),
        (
            "dns-records",
            json!({ "subdomain_id": 1, "record_type": "A", "target": "example.com" }),
            "target",
        ),
        (
            "deployments",
            json!({ "app_id": deployment.app_id, "environment_id": deployment.environment_id }),
            "app_id",
        ),
        (
            "subscriptions",
            json!({ "service_kind": "vps", "plan_name": "VPS", "currency": "IDR", "billing_cycle": "multi_year" }),
            "cycle_months",
        ),
        (
            "subscriptions",
            json!({
                "service_kind": "vps", "plan_name": "VPS", "currency": "IDR",
                "payment_method": "Kartu 4111 1111 1111 1111",
            }),
            "payment_method",
        ),
        (
            "providers",
            json!({ "name": "Cloud", "manage_url": "javascript:alert(1)" }),
            "manage_url",
        ),
        (
            "teams",
            json!({ "name": "Platform", "details": { "lifecycle": "active", "notes": "password: hunter2" } }),
            "details.notes",
        ),
        ("kinds", json!({ "category": "compute", "label": "日本語" }), "label"),
    ] {
        let mut input = input;

        if input["details"].is_null() {
            input["details"] = json!({ "lifecycle": "active" });
        }

        app.post(format!("/{path}"))
            .acting_as(&user)
            .json(input)
            .await
            .assert_invalid(&[field]);
    }

    Ok(())
}

#[laravel::test]
async fn json_that_cannot_be_read_is_refused_as_json(app: Application) -> laravel::Result<()> {
    for user in [
        User::factory().create().await?,
        User::factory().editor().create().await?,
    ] {
        let response = app
            .post("/clients")
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .body("{")
            .acting_as(&user)
            .await;
        response.assert_status(400);
        let kind = response.header("content-type").unwrap_or_default().to_owned();
        assert!(kind.starts_with("application/json"), "{:?} got {kind}", user.role);
        assert!(response.json()["message"].is_string(), "{}", response.text());
    }
    assert_eq!(Client::query().count().await?, 0);

    Ok(())
}

#[test]
fn hostnames_belong_to_the_domain_someone_registered() {
    for (hostname, domain) in [
        ("example.com", Some("example.com")),
        ("a.b.example.com", Some("example.com")),
        ("*.app.example.co.id", Some("example.co.id")),
        ("someone.github.io", Some("github.io")),
        ("printer.kantor.lan", Some("kantor.lan")),
        ("co.id", None),
        ("com", None),
        ("@", None),
    ] {
        assert_eq!(registrable_domain(hostname), domain, "{hostname}");
    }
}

#[test]
fn panel_addresses_are_kept_without_credentials_or_sessions() {
    for (address, cleaned) in [
        ("panel.example.com/", Some("https://panel.example.com")),
        ("http://user:pw@example.com/a/?b=1#c", Some("http://example.com/a?b=1")),
        (
            "https://example.com:2083/cpsess1234567890/frontend/index.html",
            Some("https://example.com:2083"),
        ),
        ("example.com:2083", Some("https://example.com:2083")),
        ("javascript:alert(1)", None),
        ("ftp://example.com", None),
        ("bukan alamat", None),
    ] {
        assert_eq!(urls::clean(address).as_deref(), cleaned, "{address}");
    }
}

#[test]
fn a_blank_field_is_unknown_unless_it_was_marked() {
    assert_eq!(FieldState::of(None, Some("Contoh Registrar")), FieldState::Filled);
    assert_eq!(FieldState::of(None, Some(" ")), FieldState::Unknown);
    assert_eq!(FieldState::of(None, None), FieldState::Unknown);
    assert_eq!(
        FieldState::of(Some(FieldState::NotApplicable), None),
        FieldState::NotApplicable
    );
}

#[laravel::test]
async fn marking_a_field_again_replaces_its_state(_app: Application) -> laravel::Result<()> {
    let domain = Domain::factory().create().await?;
    FieldMeta::mark(&domain, "care", "mail_at", FieldState::Unknown).await?;
    FieldMeta::mark(&domain, "care", "mail_at", FieldState::NotApplicable).await?;

    let states: Vec<FieldState> = FieldMeta::query().pluck(FieldMeta::state).await?;

    assert_eq!(states, [FieldState::NotApplicable]);

    Ok(())
}

#[laravel::test]
async fn impossible_relations_are_rejected(app: Application) -> laravel::Result<()> {
    let domain = Domain::factory().create().await?;
    let provider = Provider::factory().create().await?;
    let deployment = Deployment::factory().create().await?;
    let team = create!(Team { name: "Platform" }).await?;
    let store = create!(DataStore { name: "postgres" }).await?;

    assert!(relate(&provider, RelationType::RegisteredAt, &domain).await.is_err());
    assert!(relate(&store, RelationType::ReplicaOf, &store).await.is_err());
    assert!(relate(&deployment, RelationType::DependsOn, &deployment).await.is_err());

    team.clone().delete().await?;
    assert!(relate(&deployment, RelationType::OwnedBy, &team).await.is_err());

    app.assert_database_empty("relations").await;

    Ok(())
}

#[laravel::test]
async fn an_app_is_deployed_once_per_environment_and_location(_app: Application) -> laravel::Result<()> {
    let service = App::factory().create().await?;
    let environment = Environment::factory().create().await?;
    let deployment = || create!(Deployment::factory() { app: &service, environment: &environment });

    deployment().await?;
    create!(Deployment::factory() { app: &service, environment: &environment, location: "Jakarta" }).await?;

    assert!(deployment().await.is_err());

    Ok(())
}

#[laravel::test]
async fn an_environment_with_deployments_is_never_deleted(app: Application) -> laravel::Result<()> {
    let environment = Environment::factory().create().await?;
    create!(Deployment::factory() { environment: &environment }).await?;

    assert!(delete_entity(&environment, true).await.is_err());
    app.assert_model_exists(&environment).await;

    Ok(())
}

#[laravel::test]
async fn deleting_an_app_records_everything_deleted_with_it(app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;
    let service = App::query()
        .filter(App::service_name.eq("api.example.com"))
        .first_or_fail()
        .await?;

    delete_entity(&service, true).await?;

    for (table, slug) in [
        ("apps", "api-example-com"),
        ("deployments", "api-example-com-production"),
        ("workloads", "api-example-com-production-web"),
    ] {
        app.assert_database_missing(table, json!({ "slug": slug })).await;
    }

    app.assert_database_has(
        "change_history",
        json!({ "entity_type": "workload", "action": "delete" }),
    )
    .await;

    Ok(())
}

#[laravel::test]
async fn deleting_a_domain_ends_only_the_subscription_of_its_own(app: Application) -> laravel::Result<()> {
    seeders::inventory().await?;
    let domain = Domain::query()
        .filter(Domain::name.eq("example.net"))
        .first_or_fail()
        .await?;

    delete_entity(&domain, true).await?;

    app.assert_database_missing("subscriptions", json!({ "plan_name": "Domain example.net" }))
        .await;
    app.assert_database_has("subscriptions", json!({ "plan_name": "Domain example.com" }))
        .await;

    Ok(())
}

#[laravel::test]
async fn the_known_children_match_the_foreign_keys(_app: Application) -> laravel::Result<()> {
    let connection = db::default_connection()?;
    let mut expected = Vec::new();

    for child in EntityType::all() {
        for key in connection.schema().foreign_keys(child.table()).await? {
            let on_delete = match key.on_delete {
                ReferentialAction::Cascade => OnDelete::Cascade,
                ReferentialAction::SetNull => OnDelete::Detach,
                _ => OnDelete::Restrict,
            };

            expected.push(format!(
                "{}.{} -> {} {on_delete:?}",
                child.table(),
                key.columns[0],
                key.foreign_table
            ));
        }
    }

    let mut known: Vec<_> = EntityType::all()
        .flat_map(|parent| parent.children().into_iter().map(move |child| (parent, child)))
        .map(|(parent, child)| {
            let table = child.entity_type.table();

            format!(
                "{table}.{} -> {} {:?}",
                child.foreign_key,
                parent.table(),
                child.on_delete
            )
        })
        .collect();

    expected.sort();
    known.sort();

    assert_eq!(known, expected);

    Ok(())
}

#[laravel::test]
async fn hop_listener_ports_must_be_between_1_and_65535(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let hop = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    let listener = |port: Value| {
        json!({
            "hop_id": hop.id,
            "port": port,
            "protocol": "tcp",
            "details": { "lifecycle": "active" },
        })
    };

    for port in [json!(0), json!(65536), json!(-1), json!("abc")] {
        app.post("/hop-listeners")
            .acting_as(&user)
            .json(listener(port))
            .await
            .assert_invalid_messages(&[("port", "Isi port antara 1 dan 65535.")]);
    }

    app.assert_database_empty("hop_listeners").await;

    for port in [json!(1), json!(65535)] {
        app.post("/hop-listeners")
            .acting_as(&user)
            .json(listener(port.clone()))
            .await
            .assert_valid(&[]);
        app.assert_database_has("hop_listeners", json!({ "hop_id": hop.id, "port": port }))
            .await;
    }

    app.post("/hop-listeners")
        .acting_as(&user)
        .json(json!({
            "hop_id": hop.id,
            "protocol": "tcp",
            "details": { "lifecycle": "active" },
        }))
        .await
        .assert_valid(&[]);
    app.post("/hop-listeners")
        .acting_as(&user)
        .json(listener(json!(null)))
        .await
        .assert_valid(&[]);
    app.assert_database_has("hop_listeners", json!({ "hop_id": hop.id, "port": null }))
        .await;

    Ok(())
}

#[laravel::test]
async fn workload_listen_ports_must_be_between_1_and_65535(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let deployment = Deployment::factory().create().await?;
    let workload = |port: Value| {
        json!({
            "deployment_id": deployment.id,
            "role": "web",
            "listen_port": port,
            "details": { "lifecycle": "active" },
        })
    };

    for port in [json!(0), json!(65536), json!(-1), json!("abc")] {
        app.post("/workloads")
            .acting_as(&user)
            .json(workload(port))
            .await
            .assert_invalid_messages(&[("listen_port", "Isi port antara 1 dan 65535.")]);
    }

    app.assert_database_empty("workloads").await;

    for port in [json!(1), json!(65535)] {
        app.post("/workloads")
            .acting_as(&user)
            .json(workload(port.clone()))
            .await
            .assert_valid(&[]);
        app.assert_database_has(
            "workloads",
            json!({ "deployment_id": deployment.id, "listen_port": port }),
        )
        .await;
    }

    app.post("/workloads")
        .acting_as(&user)
        .json(json!({
            "deployment_id": deployment.id,
            "role": "web",
            "details": { "lifecycle": "active" },
        }))
        .await
        .assert_valid(&[]);
    app.post("/workloads")
        .acting_as(&user)
        .json(workload(json!(null)))
        .await
        .assert_valid(&[]);
    app.assert_database_has(
        "workloads",
        json!({ "deployment_id": deployment.id, "listen_port": null }),
    )
    .await;

    Ok(())
}

#[laravel::test]
async fn template_hop_rule_storage_and_connection_ports_must_be_between_1_and_65535(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let environment = create!(Environment::factory() { name: "Production" }).await?;
    let hop = create!(Hop {
        name: "proxy",
        category: HopCategory::Proxy
    })
    .await?;
    let listener = create!(HopListener {
        hop: &hop,
        port: 443u16
    })
    .await?;
    let template = StackTemplate::query()
        .filter(StackTemplate::slug.eq("laravel-shared-nginx"))
        .first_or_fail()
        .await?;
    let server = create!(ComputeNode {
        name: "srv-1",
        category: ComputeCategory::Host,
        kind: "vps"
    })
    .await?;

    for port in [json!(0), json!(65536), json!(-1), json!("abc")] {
        app.post(format!("/templates/{}/applications", template.id))
            .acting_as(&user)
            .json(json!({
                "service_name": "app.example.com",
                "environment_id": environment.id,
                "listener_id": listener.id,
                "listen_port": port,
            }))
            .await
            .assert_invalid_messages(&[("listen_port", "Isi port antara 1 dan 65535.")]);

        app.post("/hop-rules")
            .acting_as(&user)
            .json(json!({
                "listener_id": listener.id,
                "target_hop_id": hop.id,
                "target_port": port,
                "details": { "lifecycle": "active" },
            }))
            .await
            .assert_invalid_messages(&[("target_port", "Isi port antara 1 dan 65535.")]);

        app.post("/backup-destinations")
            .acting_as(&user)
            .json(json!({
                "name": "sftp-test",
                "kind": "sftp",
                "host": "backup.example.com",
                "port": port,
                "username": "backup",
            }))
            .await
            .assert_invalid_messages(&[("port", "Isi port antara 1 dan 65535.")]);

        app.post("/server-connections")
            .acting_as(&user)
            .json(json!({
                "compute_node_id": server.id,
                "host": "192.0.2.10",
                "port": port,
                "username": "root",
            }))
            .await
            .assert_invalid_messages(&[("port", "Isi port antara 1 dan 65535.")]);
    }

    Ok(())
}
