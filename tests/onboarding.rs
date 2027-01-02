use app::models::{Domain, LinkedAccount, User};
use laravel::http::client::{self, HttpFake};
use laravel::testing::prelude::*;

/// An account with one domain and one server.
fn hostinger() -> HttpFake {
    client::fake()
        .with(
            "hostinger.com/api/domains/v1/portfolio",
            client::response().json(json!([{ "domain": "toko.example", "status": "active", "expires_at": null }])),
        )
        .with(
            "hostinger.com/api/domains/v1/portfolio/*",
            client::response().json(json!({ "name_servers": { "ns1": "ns1.dns-parking.com" } })),
        )
        .with(
            "hostinger.com/api/dns/v1/zones/*",
            client::response()
                .json(json!([{ "name": "www", "type": "A", "ttl": 300, "records": [{ "content": "192.0.2.10" }] }])),
        )
        .with(
            "hostinger.com/api/vps/v1/virtual-machines",
            client::response()
                .json(json!([{ "id": 1, "plan": "KVM 1", "hostname": "server-toko", "state": "running", "ipv4": [] }])),
        )
        .with(
            "hostinger.com/api/billing/v1/subscriptions",
            client::response().json(json!([])),
        )
}

/// Links that account, with the inventory left alone until somebody looked at it.
async fn link_for_review(app: &Application, user: &User) -> laravel::Result<LinkedAccount> {
    app.post("/linked-accounts")
        .json(json!({ "source": "hostinger", "name": "Hostinger", "token": "toko-token", "review": true }))
        .acting_as(user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    LinkedAccount::query().first_or_fail().await
}

#[laravel::test]
async fn whoever_installs_it_is_walked_through_filling_it_once(app: Application) -> laravel::Result<()> {
    app.post("/setup")
        .form([
            ("name", "Rani"),
            ("email", "rani@example.com"),
            ("password", "kata sandi aman"),
            ("password_confirmation", "kata sandi aman"),
        ])
        .await
        .assert_redirect_to("/");
    let user = User::query().first_or_fail().await?;

    app.get("/").acting_as(&user).await.assert_redirect_to("/onboarding");
    app.get("/onboarding")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Onboarding/Installing")
        .equals("user.is_new", true)
        .has_count("accounts", 0)
        .has_count("connections", 0)
        .has_count("channels", 0);

    app.post("/onboarding").acting_as(&user).await.assert_redirect_to("/");
    app.get("/")
        .acting_as(&User::find_or_fail(user.id).await?)
        .await
        .assert_ok()
        .assert_inertia()
        .component("Home")
        .equals("user.is_new", false);

    Ok(())
}

#[laravel::test]
async fn people_who_are_added_later_are_shown_what_they_may_do(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    for role in ["admin", "editor", "viewer"] {
        let email = format!("{role}@example.com");
        app.post("/users")
            .json(json!({
                "name": "Budi",
                "email": email,
                "role": role,
                "password": "kata sandi aman",
                "access": { "sees_all_clients": true, "client_ids": [], "project_ids": [], "storages": [] },
            }))
            .acting_as(&admin)
            .await
            .assert_valid(&[]);
        let user = User::query().filter(User::email.eq(&email)).first_or_fail().await?;

        app.get("/").acting_as(&user).await.assert_redirect_to("/onboarding");
        app.get("/onboarding")
            .acting_as(&user)
            .await
            .assert_ok()
            .assert_inertia()
            .component("Onboarding/Joining")
            .missing("accounts")
            .missing("channels");
        app.post("/onboarding").acting_as(&user).await.assert_redirect_to("/");
        app.get("/")
            .acting_as(&User::find_or_fail(user.id).await?)
            .await
            .assert_ok();
    }

    Ok(())
}

#[laravel::test]
async fn an_account_is_only_recorded_once_it_was_recognized(app: Application) -> laravel::Result<()> {
    let user = User::factory().newcomer().create().await?;
    let _http = hostinger();
    link_for_review(&app, &user).await?;

    app.assert_database_count("domains", 0).await;
    app.assert_database_count("compute_nodes", 0).await;
    app.get("/onboarding")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("accounts.0.domains", 1)
        .equals("contents.0.domains", json!(["toko.example"]))
        .equals("contents.0.servers", json!(["server-toko"]))
        .equals("contents.0.is_recorded", false);

    app.post("/onboarding/records")
        .acting_as(&user)
        .await
        .assert_redirect()
        .assert_valid(&[]);

    assert!(Domain::query().filter(Domain::name.eq("toko.example")).exists().await?);
    app.assert_database_count("compute_nodes", 1).await;
    app.assert_database_count("zone_checks", 1).await;
    app.get("/onboarding")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("contents.0.is_recorded", true);

    Ok(())
}

#[laravel::test]
async fn the_wrong_account_leaves_nothing_behind(app: Application) -> laravel::Result<()> {
    let user = User::factory().newcomer().create().await?;
    let _http = hostinger();
    let account = link_for_review(&app, &user).await?;

    app.delete(format!("/linked-accounts/{}", account.id))
        .acting_as(&user)
        .await
        .assert_redirect();

    for table in [
        "linked_accounts",
        "domains",
        "dns_records",
        "compute_nodes",
        "provider_accounts",
    ] {
        app.assert_database_count(table, 0).await;
    }

    Ok(())
}
