use app::models::User;
use app::support::rclone;
use laravel::http::client;
use laravel::process;
use laravel::testing::prelude::*;

#[laravel::test]
async fn rclone_is_only_installed_as_it_was_published(app: Application) -> laravel::Result<()> {
    let installed = rclone::installed_path();
    let before = std::fs::read(&installed).ok();
    let _processes = process::fake().with("* version", process::result().exit_code(1));
    let http = client::fake()
        .with("downloads.rclone.org/*", "a program that someone changed")
        .prevent_stray_requests();

    app.command("rclone:install")
        .await
        .assert_failed()
        .assert_error_output_contains("tidak ada yang dipasang");
    http.assert_sent(|request| {
        request
            .url()
            .starts_with("https://downloads.rclone.org/v1.76.1/rclone-v1.76.1-")
    });
    assert_eq!(std::fs::read(&installed).ok(), before);

    app.post("/rclone-installation")
        .acting_as(&User::factory().create().await?)
        .await
        .assert_invalid(&["rclone"]);
    app.post("/rclone-installation")
        .acting_as(&User::factory().editor().create().await?)
        .await
        .assert_forbidden();
    assert_eq!(std::fs::read(&installed).ok(), before);

    Ok(())
}
