use laravel::db::{self, Transaction};

pub async fn migrate(_: &mut Transaction<'_>) -> laravel::Result<()> {
    let kinds = [
        ("runtime", "cloudflare_worker", "Cloudflare Workers"),
        ("runtime", "cloudflare_pages", "Cloudflare Pages"),
        ("data_store", "r2", "Cloudflare R2"),
        ("data_store", "d1", "Cloudflare D1"),
        ("data_store", "workers_kv", "Cloudflare KV"),
        ("data_store", "queues", "Cloudflare Queues"),
        ("data_resource", "kv_namespace", "Namespace KV"),
    ];

    db::table("graph_kinds")
        .insert_or_ignore(kinds.map(|(category, kind, label)| db::values! { category: category, kind: kind, label: label }))
        .await?;

    Ok(())
}
