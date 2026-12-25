use crate::topology::TopologyKind;

/// The words in a name or a kind that have an icon of their own, the most telling ones first.
const HINTS: [(&str, &str); 51] = [
    ("cloudflare_worker", "simple-icons:cloudflareworkers"),
    ("cloudflare_pages", "simple-icons:cloudflarepages"),
    ("kubernetes", "simple-icons:kubernetes"),
    ("k3s", "simple-icons:kubernetes"),
    ("kafka", "simple-icons:apachekafka"),
    ("nginx", "simple-icons:nginx"),
    ("apache", "simple-icons:apache"),
    ("traefik", "simple-icons:traefikproxy"),
    ("haproxy", "simple-icons:haproxy"),
    ("mikrotik", "simple-icons:mikrotik"),
    ("opnsense", "simple-icons:opnsense"),
    ("pfsense", "simple-icons:pfsense"),
    ("coolify", "simple-icons:coolify"),
    ("portainer", "simple-icons:portainer"),
    ("proxmox", "simple-icons:proxmox"),
    ("laravel", "simple-icons:laravel"),
    ("mariadb", "simple-icons:mariadb"),
    ("mysql", "simple-icons:mysql"),
    ("postgres", "simple-icons:postgresql"),
    ("redis", "simple-icons:redis"),
    ("mongodb", "simple-icons:mongodb"),
    ("elasticsearch", "simple-icons:elasticsearch"),
    ("rabbitmq", "simple-icons:rabbitmq"),
    ("clickhouse", "simple-icons:clickhouse"),
    ("sqlite", "simple-icons:sqlite"),
    ("ubuntu", "simple-icons:ubuntu"),
    ("debian", "simple-icons:debian"),
    ("cloudflare", "simple-icons:cloudflare"),
    ("hostinger", "simple-icons:hostinger"),
    ("digitalocean", "simple-icons:digitalocean"),
    ("digital ocean", "simple-icons:digitalocean"),
    ("vultr", "simple-icons:vultr"),
    ("linode", "simple-icons:akamai"),
    ("akamai", "simple-icons:akamai"),
    ("hetzner", "simple-icons:hetzner"),
    ("contabo", "simple-icons:contabo"),
    ("namecheap", "simple-icons:namecheap"),
    ("godaddy", "simple-icons:godaddy"),
    ("porkbun", "simple-icons:porkbun"),
    ("cpanel", "simple-icons:cpanel"),
    ("amazon", "simple-icons:amazonwebservices"),
    ("aws", "simple-icons:amazonwebservices"),
    ("google cloud", "simple-icons:googlecloud"),
    ("google maps", "simple-icons:googlemaps"),
    ("whatsapp", "simple-icons:whatsapp"),
    ("gcp", "simple-icons:googlecloud"),
    ("azure", "simple-icons:microsoftazure"),
    ("php", "simple-icons:php"),
    ("load_balancer", "lucide:workflow"),
    ("firewall", "lucide:shield"),
    ("cdn", "lucide:cloud"),
];

/// The icon of a brand that the hint mentions, or else the one of the kind.
pub fn icon_for(kind: TopologyKind, hint: &str) -> &'static str {
    let hint = hint.to_lowercase();
    let is_mentioned = |word: &str| {
        hint.match_indices(word)
            .any(|(at, _)| !hint[..at].ends_with(char::is_alphanumeric))
    };

    if let Some((_, icon)) = HINTS.iter().find(|(word, _)| is_mentioned(word)) {
        return icon;
    }

    match kind {
        TopologyKind::Internet => "lucide:globe",
        TopologyKind::Dns => "lucide:waypoints",
        TopologyKind::Ip => "lucide:ethernet-port",
        TopologyKind::Isp | TopologyKind::Cloud => "lucide:cloud",
        TopologyKind::Nat => "lucide:router",
        TopologyKind::Proxy => "lucide:split",
        TopologyKind::Certificate => "lucide:lock",
        TopologyKind::Lan => "lucide:network",
        TopologyKind::Site => "lucide:building",
        TopologyKind::Cluster => "lucide:boxes",
        TopologyKind::Platform => "lucide:cloud-cog",
        TopologyKind::Hypervisor => "lucide:layers",
        TopologyKind::Vm | TopologyKind::Host => "lucide:server",
        TopologyKind::Container => "lucide:container",
        TopologyKind::App => "lucide:app-window",
        TopologyKind::Database => "lucide:database",
        TopologyKind::Cache => "lucide:database-zap",
        TopologyKind::Storage => "lucide:hard-drive",
        TopologyKind::External => "lucide:plug",
    }
}
