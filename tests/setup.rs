use app::models::{Role, User};
use laravel::hash;
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn a_fresh_install_sends_every_visit_to_setup(app: Application) {
    app.assert_database_count("users", 0).await;

    for path in ["/", "/login", "/subdomains", "/settings/edit"] {
        app.get(path).await.assert_redirect_to("/setup");
    }

    app.get("/setup").await.assert_ok().assert_inertia().component("Setup");
}

#[laravel::test]
async fn setup_creates_exactly_one_admin(app: Application) -> laravel::Result<()> {
    app.post("/setup")
        .form([
            ("name", "Rani"),
            ("email", "Rani@example.com"),
            ("password", "kata sandi aman"),
            ("password_confirmation", "kata sandi aman"),
        ])
        .await
        .assert_redirect_to("/")
        .assert_authenticated();

    app.assert_database_count("users", 1).await;

    let user = User::query()
        .filter(User::email.eq("rani@example.com"))
        .first_or_fail()
        .await?;

    assert_eq!(user.name, "Rani");
    assert_eq!(user.role, Role::Admin);
    assert!(hash::check("kata sandi aman", &user.password).await);

    Ok(())
}

#[laravel::test]
async fn setup_is_locked_once_an_account_exists(app: Application) -> laravel::Result<()> {
    app.post("/setup")
        .form([
            ("name", "Rani"),
            ("email", "rani@example.com"),
            ("password", "kata sandi aman"),
            ("password_confirmation", "kata sandi aman"),
        ])
        .await
        .assert_redirect_to("/");

    app.post("/logout").await.assert_redirect_to("/login");

    app.get("/setup")
        .await
        .assert_not_found()
        .assert_inertia()
        .component("Error")
        .equals("error.status", 404);
    app.post("/setup")
        .form([
            ("name", "Budi"),
            ("email", "budi@example.com"),
            ("password", "kata sandi lain"),
            ("password_confirmation", "kata sandi lain"),
        ])
        .await
        .assert_not_found();

    app.assert_database_count("users", 1).await;

    app.post("/login")
        .json(json!({ "email": "rani@example.com", "password": "kata sandi aman" }))
        .await
        .assert_redirect_to("/");

    Ok(())
}

#[laravel::test]
async fn a_second_setup_submission_cannot_create_another_account(app: Application) -> laravel::Result<()> {
    create!(User::factory() {
        name: "Rani",
        email: "rani@example.com",
    })
    .await?;

    app.post("/setup")
        .form([
            ("name", "Budi"),
            ("email", "budi@example.com"),
            ("password", "kata sandi lain"),
            ("password_confirmation", "kata sandi lain"),
        ])
        .await
        .assert_not_found();

    app.assert_database_count("users", 1).await;

    Ok(())
}

#[laravel::test]
async fn setup_rejects_a_password_that_was_not_confirmed(app: Application) {
    app.post("/setup")
        .from("/setup")
        .form([
            ("name", "Rani"),
            ("email", "rani@example.com"),
            ("password", "kata sandi aman"),
            ("password_confirmation", "beda"),
        ])
        .await
        .assert_redirect_back_with_errors(&["password_confirmation"]);

    app.assert_database_count("users", 0).await;
}

#[laravel::test]
async fn setup_requires_password_confirmation(app: Application) {
    app.post("/setup")
        .from("/setup")
        .form([
            ("name", "Rani"),
            ("email", "rani@example.com"),
            ("password", "kata sandi aman"),
            ("password_confirmation", ""),
        ])
        .await
        .assert_redirect_back_with_errors(&["password_confirmation"]);

    app.assert_database_count("users", 0).await;
}
