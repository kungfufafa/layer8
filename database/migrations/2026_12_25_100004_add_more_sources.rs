use laravel::db::Transaction;

const SOURCES: [&str; 21] = [
    "cloudflare",
    "contabo",
    "coolify",
    "cpanel",
    "digitalocean",
    "dokploy",
    "godaddy",
    "hetzner",
    "hostinger",
    "idcloudhost",
    "kubernetes",
    "linode",
    "mikrotik",
    "namecheap",
    "opnsense",
    "pfsense",
    "porkbun",
    "portainer",
    "proxmox",
    "vultr",
    "whm",
];

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("linked_accounts", |table| {
            table.enumeration("source", SOURCES).change();
        })
        .await
}
