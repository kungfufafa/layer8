use app::models::{Hop, HopCategory, HopListener, HopRule, User};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn a_hop_rule_needs_somewhere_to_send_requests(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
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
    let other = create!(Hop {
        name: "backend",
        category: HopCategory::Proxy
    })
    .await?;

    app.post("/hop-rules")
        .acting_as(&user)
        .json(json!({ "listener_id": listener.id, "match_host": "app.example.com", "target_port": 8080, "details": { "lifecycle": "active" } }))
        .await
        .assert_invalid(&["target_hop_id"]);
    app.assert_database_empty("hop_rules").await;

    app.post("/hop-rules")
        .acting_as(&user)
        .json(json!({ "listener_id": listener.id, "target_hop_id": other.id, "details": { "lifecycle": "active" } }))
        .await
        .assert_valid(&[]);
    let rule = HopRule::query().first_or_fail().await?;

    app.put(format!("/hop-rules/{}", rule.id))
        .acting_as(&user)
        .json(json!({ "listener_id": listener.id, "match_host": "app.example.com", "details": { "lifecycle": "active" } }))
        .await
        .assert_invalid(&["target_hop_id"]);
    app.assert_database_has("hop_rules", json!({ "id": rule.id, "target_hop_id": other.id }))
        .await;

    Ok(())
}
