use app::models::User;
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn every_page_needs_a_login(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;

    for path in [
        "/subdomains",
        "/problems",
        "/renewals",
        "/changes",
        "/templates",
        "/settings/edit",
    ] {
        app.get(path).await.assert_redirect_to("/login");
    }

    app.get("/login").await.assert_ok().assert_inertia().component("Login");

    Ok(())
}

#[laravel::test]
async fn someone_logs_in_and_out(app: Application) -> laravel::Result<()> {
    create!(User::factory() { email: "rani@example.com" }).await?;

    app.post("/login")
        .json(json!({ "email": "rani@example.com", "password": "salah" }))
        .await
        .assert_invalid(&["email"]);

    app.post("/login")
        .json(json!({ "email": "Rani@example.com", "password": "password" }))
        .await
        .assert_redirect_to("/subdomains");

    Ok(())
}

#[laravel::test]
async fn a_password_is_changed_with_the_current_one(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.put("/password")
        .acting_as(&user)
        .json(json!({
            "current_password": "salah",
            "password": "kata sandi baru",
            "password_confirmation": "kata sandi baru",
        }))
        .await
        .assert_invalid(&["current_password"]);

    app.put("/password")
        .acting_as(&user)
        .json(json!({
            "current_password": "password",
            "password": "kata sandi baru",
            "password_confirmation": "kata sandi baru",
        }))
        .await
        .assert_valid(&[]);

    app.post("/login")
        .json(json!({ "email": user.email, "password": "kata sandi baru" }))
        .await
        .assert_redirect_to("/subdomains");

    Ok(())
}
