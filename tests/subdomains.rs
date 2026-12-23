use laravel::testing::prelude::*;

#[laravel::test]
async fn the_index_lists_subdomains_with_their_hops(app: Application) {
    app.get("/subdomains")
        .await
        .assert_ok()
        .assert_inertia()
        .component("Subdomains/Index")
        .first("subdomains", |subdomain| {
            subdomain
                .equals("name", "www.example.com")
                .equals("hops.0.kind", "dns")
                .etc()
        });
}
