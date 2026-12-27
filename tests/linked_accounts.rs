use app::actions::{apply_differences, publish_difference, sync_accounts};
use app::graph::{Comparison, Graph};
use app::models::{
    ComputeCategory, ComputeNode, DnsRecord, EntityType, HostType, LinkedAccount, Provider, Source, Subdomain,
    SyncFailure, User,
};
use app::sources::Observation;
use laravel::http::client::{self, FakeHandler, HttpFake, Request};
use laravel::model::{create, update};
use laravel::testing::prelude::*;

/// Every token that ends with "-token" belongs to an account with one domain and one server, named
/// after what precedes it.
fn hostinger() -> HttpFake {
    let of_account = |answer: fn(&str) -> serde_json::Value| {
        move |request: &Request| {
            let authorization = request.header("authorization").unwrap_or_default();

            match authorization
                .strip_prefix("Bearer ")
                .and_then(|token| token.strip_suffix("-token"))
            {
                Some(name) => client::response().json(answer(name)),
                None => client::response()
                    .status(401)
                    .json(json!({ "message": "Unauthenticated." })),
            }
        }
    };

    client::fake()
        .with(
            "hostinger.com/api/domains/v1/portfolio",
            of_account(|name| json!([{ "domain": format!("{name}.example"), "status": "active", "expires_at": null }])),
        )
        .with(
            "hostinger.com/api/domains/v1/portfolio/*",
            of_account(|_| json!({ "name_servers": { "ns1": "ns1.dns-parking.com" } })),
        )
        .with(
            "hostinger.com/api/dns/v1/zones/*",
            of_account(|_| json!([{ "name": "www", "type": "A", "ttl": 300, "records": [{ "content": "192.0.2.10" }] }])),
        )
        .with(
            "hostinger.com/api/vps/v1/virtual-machines",
            of_account(|name| {
                json!([{ "id": 1, "plan": "KVM 1", "hostname": format!("server-{name}"), "state": "running", "ipv4": [] }])
            }),
        )
        .with("hostinger.com/api/billing/v1/subscriptions", of_account(|_| json!([])))
}

fn input(name: &str, token: &str) -> serde_json::Value {
    json!({ "source": "hostinger", "name": name, "token": token })
}

async fn compare() -> laravel::Result<Comparison> {
    Ok(Graph::load().await?.compare())
}

async fn apply_all() -> laravel::Result<usize> {
    let keys: Vec<_> = compare()
        .await?
        .differences
        .into_iter()
        .map(|difference| difference.key)
        .collect();

    apply_differences(&keys).await
}

#[laravel::test]
async fn accounts_at_the_same_provider_are_kept_apart(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let known = create!(Provider::factory() { name: "Akun Hostinger" }).await?;
    let http = hostinger();

    for (name, token) in [("Hostinger", "toko-token"), ("Hostinger kantor", "kantor-token")] {
        app.post("/linked-accounts")
            .json(input(name, token))
            .acting_as(&user)
            .await
            .assert_redirect()
            .assert_valid(&[]);
    }

    apply_all().await?;
    assert!(compare().await?.differences.is_empty());

    let accounts = LinkedAccount::query().order_by(LinkedAccount::id).get().await?;
    assert_eq!(accounts[0].provider_id, Some(known.id));
    let added = Provider::query()
        .filter(Provider::name.eq("Hostinger kantor"))
        .first_or_fail()
        .await?;
    assert_eq!(accounts[1].provider_id, Some(added.id));
    assert_eq!(Provider::query().count().await?, 2);

    for (name, provider) in [("server-toko", &known), ("server-kantor", &added)] {
        let server = ComputeNode::query()
            .filter(ComputeNode::name.eq(name))
            .first_or_fail()
            .await?;
        assert_eq!(server.provider_id, Some(provider.id));
    }

    // A record is changed with the token of the account that hosts its domain...
    let subdomain = Subdomain::query()
        .filter(Subdomain::hostname.eq("www.kantor.example"))
        .first_or_fail()
        .await?;
    let mut record = DnsRecord::query()
        .filter(DnsRecord::subdomain_id.eq(subdomain.id))
        .first_or_fail()
        .await?;
    update!(record { target: "192.0.2.20" }).await?;
    let found = compare().await?.differences;
    assert_eq!(found[0].source.as_str(), "Hostinger kantor");
    publish_difference(&found[0].key).await?;

    http.assert_sent(|request| {
        request.method() == "PATCH" && request.has_header("authorization", "Bearer kantor-token")
    });
    http.assert_not_sent(|request| {
        request.method() != "GET" && request.has_header("authorization", "Bearer toko-token")
    });

    Ok(())
}

#[laravel::test]
async fn a_server_is_only_gone_when_its_own_account_no_longer_has_it(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _http = hostinger();

    for (name, token) in [("Satu", "satu-token"), ("Dua", "dua-token")] {
        app.post("/linked-accounts")
            .json(input(name, token))
            .acting_as(&user)
            .await
            .assert_valid(&[]);
    }
    apply_all().await?;

    let second = Provider::query()
        .filter(Provider::name.eq("Dua"))
        .first_or_fail()
        .await?;
    create!(ComputeNode {
        name: "server-lama",
        category: ComputeCategory::Host,
        host_type: HostType::Vps,
        provider: &second,
    })
    .await?;

    let found: Vec<_> = compare()
        .await?
        .differences
        .into_iter()
        .map(|difference| (difference.source.to_string(), difference.entity_type, difference.label))
        .collect();
    assert_eq!(
        found,
        [("Dua".to_owned(), EntityType::ComputeNode, "server-lama".to_owned())]
    );

    Ok(())
}

#[laravel::test]
async fn a_token_is_never_shown_or_stored_readably(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _http = hostinger();

    app.post("/linked-accounts")
        .json(input("Hostinger", "toko-token"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);

    let account = LinkedAccount::query().first_or_fail().await?;
    assert!(!account.token.contains("toko-token"));
    assert_eq!(account.access()?.token, "toko-token");

    for path in ["/syncs", "/domains", "/providers"] {
        app.get(path)
            .acting_as(&user)
            .await
            .assert_ok()
            .assert_dont_see("toko-token")
            .assert_dont_see(&account.token);
    }

    app.post("/linked-accounts")
        .form(input("Lain", "salah"))
        .acting_as(&user)
        .await
        .assert_invalid(&["token"])
        .assert_session_has_input("name", "Lain")
        .assert_session_missing_input("token");

    Ok(())
}

#[laravel::test]
async fn an_account_is_only_linked_with_a_token_that_works(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let link = async |name: &str, token: &str| {
        app.post("/linked-accounts")
            .json(input(name, token))
            .acting_as(&user)
            .await
    };

    {
        let _http = hostinger();
        link("Hostinger", "salah")
            .await
            .assert_invalid_messages(&[("token", "menolak")]);
        link("Hostinger", "").await.assert_invalid(&["token"]);
        link("Hostinger", "bukan\u{7}tokén").await.assert_invalid(&["token"]);
        link("Hostinger", "toko-token").await.assert_valid(&[]);
        link("Hostinger", "lain-token").await.assert_invalid(&["name"]);
        link("Hostinger 2", "toko-token")
            .await
            .assert_invalid_messages(&[("token", "sudah terhubung")]);
    }

    for (status, message) in [
        (400, "menolak"),
        (500, "tidak bisa dihubungi"),
        (404, "tidak bisa dibaca"),
    ] {
        let _http = client::fake().with("*", status);
        link("Lain", "lain-token")
            .await
            .assert_invalid_messages(&[("token", message)]);
    }

    assert_eq!(LinkedAccount::query().count().await?, 1);

    app.post("/logout").acting_as(&user).await;
    app.post("/linked-accounts")
        .json(input("Tamu", "tamu-token"))
        .await
        .assert_unauthorized();

    Ok(())
}

#[laravel::test]
async fn a_router_or_panel_is_only_linked_once(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    // Everyone sees other servers in Portainer, but there is only one router at an address...
    let _http = client::fake()
        .with("/rest/system/identity", json!({ "name": "MikroTik" }))
        .with("/rest/*", json!([]))
        .with("/docker/containers/json*", json!([]))
        .with("/api/endpoints*", |request: &Request| {
            let id = if request.has_header("x-api-key", "toko") { 1 } else { 2 };

            json!([{ "Id": id, "Name": format!("docker-{id}"), "Type": 1, "Status": 1, "URL": "unix:///var/run/docker.sock" }])
        });
    let link = async |source: &str, name: &str, address: &str, token: &str| {
        app.post("/linked-accounts")
            .json(json!({ "source": source, "name": name, "address": address, "token": token }))
            .acting_as(&user)
            .await
    };
    let is_known = [("token", "sudah terhubung")];

    link("mikrotik", "Kantor", "192.0.2.1", "admin:a")
        .await
        .assert_valid(&[]);
    link("mikrotik", "Kantor 2", "192.0.2.1", "other:b")
        .await
        .assert_invalid_messages(&is_known);
    link("mikrotik", "Gudang", "192.0.2.2", "admin:a")
        .await
        .assert_valid(&[]);

    link("portainer", "Toko", "192.0.2.3", "toko").await.assert_valid(&[]);
    link("portainer", "Toko 2", "192.0.2.3", "toko")
        .await
        .assert_invalid_messages(&is_known);
    link("portainer", "Kasir", "192.0.2.3", "kasir").await.assert_valid(&[]);
    link("portainer", "Cabang", "192.0.2.4", "toko").await.assert_valid(&[]);

    Ok(())
}

#[laravel::test]
async fn it_is_said_what_is_wrong_with_an_own_address(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let answers: [(FakeHandler, &str); 6] = [
        (401.into(), "token"),
        (403.into(), "token"),
        (404.into(), "address"),
        (500.into(), "address"),
        ("<html>Selamat datang</html>".into(), "address"),
        (client::failed_connection(), "address"),
    ];

    for (answer, field) in answers {
        let _http = client::fake().with("192.0.2.1*", answer);
        app.post("/linked-accounts")
            .json(json!({ "source": "mikrotik", "name": "Kantor", "address": "192.0.2.1", "token": "admin:a" }))
            .acting_as(&user)
            .await
            .assert_invalid(&[field]);
    }

    Ok(())
}

#[laravel::test]
async fn a_wrong_password_at_contabo_is_told_from_an_outage(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let refused = json!({ "error": "invalid_grant", "error_description": "Account is not fully set up" });
    let answers = [(400, "menolak"), (401, "menolak"), (503, "tidak bisa dihubungi")];

    for (status, message) in answers {
        let _http = client::fake().with(
            "auth.contabo.com/*",
            client::response().status(status).json(refused.clone()),
        );
        app.post("/linked-accounts")
            .json(json!({ "source": "contabo", "name": "Contabo", "token": "id:secret:user:password" }))
            .acting_as(&user)
            .await
            .assert_invalid_messages(&[("token", message)]);
    }

    // One of the four parts is missing...
    let http = client::fake();
    app.post("/linked-accounts")
        .json(json!({ "source": "contabo", "name": "Contabo", "token": "id:secret:user" }))
        .acting_as(&user)
        .await
        .assert_invalid_messages(&[("token", "menolak")]);
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn an_account_can_be_renamed_get_a_new_token_or_be_unlinked(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let _http = hostinger();
    app.post("/linked-accounts")
        .json(input("Hostinger", "toko-token"))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    apply_all().await?;

    let mut account = LinkedAccount::query().first_or_fail().await?;
    let path = format!("/linked-accounts/{}", account.id);
    let change = async |name: &str, token: &str| {
        app.put(&path)
            .json(json!({ "name": name, "token": token }))
            .acting_as(&user)
            .await
    };

    change("Hostinger toko", "").await.assert_valid(&[]);
    account.refresh().await?;
    assert_eq!(account.name, "Hostinger toko");
    assert_eq!(account.access()?.token, "toko-token");

    change("Lain", "salah").await.assert_invalid(&["token"]);
    account.refresh().await?;
    assert_eq!(account.name, "Hostinger toko");
    assert_eq!(account.access()?.token, "toko-token");

    change("Hostinger toko", "baru-token").await.assert_valid(&[]);
    account.refresh().await?;
    assert_eq!(account.access()?.token, "baru-token");
    assert_eq!(account.observation.domains[0].name, "baru.example");

    app.delete(&path).acting_as(&user).await.assert_redirect();
    assert_eq!(LinkedAccount::query().count().await?, 0);
    assert_eq!(ComputeNode::query().count().await?, 1);
    assert_eq!(Provider::query().count().await?, 1);
    assert!(compare().await?.differences.is_empty());

    Ok(())
}

#[laravel::test]
async fn a_token_that_cant_be_decrypted_only_has_to_be_entered_again(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let http = hostinger();
    let account = create!(LinkedAccount::factory() {
        source: Source::Hostinger,
        name: "Hostinger",
        token: "encrypted with a lost key"
    })
    .await?;

    sync_accounts().await?;
    http.assert_nothing_sent();
    app.get("/syncs")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("accounts.0.failure", "unauthorized");

    app.put(format!("/linked-accounts/{}", account.id))
        .json(json!({ "name": "Hostinger", "token": "toko-token" }))
        .acting_as(&user)
        .await
        .assert_valid(&[]);
    let account = LinkedAccount::find_or_fail(account.id).await?;
    assert_eq!(account.failure, None::<SyncFailure>);
    assert!(account.synced_at.is_some());

    Ok(())
}

#[laravel::test]
async fn it_is_shown_how_much_an_account_holds(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let router = json!({
        "gateway": {
            "name": "kantor",
            "addresses": ["203.0.113.5"],
            "forwards": [{
                "address": "203.0.113.5",
                "protocol": "tcp",
                "port": 443,
                "target": "10.0.0.10",
                "target_port": 443,
                "note": ""
            }],
            "left_out": 2
        }
    });
    let app_named = |name: &str| json!({ "service_name": name, "runtime_kind": "docker", "databases": [] });
    let panel = json!({
        "hosts": [{ "found": { "workloads": [app_named("toko.example"), app_named("worker")] } }]
    });
    for (source, name, observation) in [(Source::Mikrotik, "Kantor", router), (Source::Coolify, "Panel", panel)] {
        create!(LinkedAccount::factory() {
            source,
            name,
            observation: serde_json::from_value::<Observation>(observation)?
        })
        .await?;
    }

    app.get("/syncs")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .equals("accounts.0.forwards", 1)
        .equals("accounts.0.left_out", 2)
        .equals("accounts.0.apps", 0)
        .equals("accounts.1.servers", 1)
        .equals("accounts.1.apps", 2);

    Ok(())
}
