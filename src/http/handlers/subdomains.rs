use laravel::inertia::{self, Page, props};
use serde::Serialize;

#[derive(Serialize)]
struct Subdomain {
    id: u32,
    name: &'static str,
    environment: &'static str,
    status: &'static str,
    owner: &'static str,
    checked_minutes_ago: u32,
    hops: Vec<Hop>,
}

#[derive(Serialize)]
struct Hop {
    kind: &'static str,
    name: &'static str,
    detail: &'static str,
}

pub async fn index() -> Page {
    inertia::render("Subdomains/Index", props! { subdomains => sample_subdomains() })
}

// Placeholder rows until subdomains are stored. Only reserved example domains and
// documentation IP ranges belong here, because the repository is public.
fn sample_subdomains() -> Vec<Subdomain> {
    let hop = |kind, name, detail| Hop { kind, name, detail };

    vec![
        Subdomain {
            id: 1,
            name: "www.example.com",
            environment: "production",
            status: "healthy",
            owner: "Web",
            checked_minutes_ago: 2,
            hops: vec![
                hop("dns", "edge.example.net", "CNAME, TTL 300"),
                hop("cdn", "Edge CDN", "Cache statis, TLS 1.3"),
                hop("load_balancer", "lb-public", "192.0.2.10:443"),
                hop("workload", "web", "Deployment, 4 replika"),
                hop("data", "redis-cache", "Redis, 1 node"),
            ],
        },
        Subdomain {
            id: 2,
            name: "api.example.com",
            environment: "production",
            status: "degraded",
            owner: "Platform",
            checked_minutes_ago: 1,
            hops: vec![
                hop("dns", "192.0.2.10", "A, TTL 60"),
                hop("load_balancer", "lb-public", "192.0.2.10:443"),
                hop("ingress", "gateway", "Host api.example.com, path /"),
                hop("workload", "api", "Deployment, 6 replika"),
                hop("data", "postgres-main", "PostgreSQL, primary + 2 replica"),
            ],
        },
        Subdomain {
            id: 3,
            name: "auth.example.com",
            environment: "production",
            status: "healthy",
            owner: "Platform",
            checked_minutes_ago: 4,
            hops: vec![
                hop("dns", "192.0.2.10", "A, TTL 300"),
                hop("load_balancer", "lb-public", "192.0.2.10:443"),
                hop("ingress", "gateway", "Host auth.example.com, path /"),
                hop("workload", "identity", "Deployment, 3 replika"),
                hop("data", "postgres-identity", "PostgreSQL, primary"),
            ],
        },
        Subdomain {
            id: 4,
            name: "files.example.com",
            environment: "production",
            status: "healthy",
            owner: "Storage",
            checked_minutes_ago: 7,
            hops: vec![
                hop("dns", "edge.example.net", "CNAME, TTL 300"),
                hop("cdn", "Edge CDN", "Signed URL"),
                hop("data", "bucket-files", "Object storage"),
            ],
        },
        Subdomain {
            id: 5,
            name: "reports.example.com",
            environment: "production",
            status: "down",
            owner: "Data",
            checked_minutes_ago: 1,
            hops: vec![
                hop("dns", "198.51.100.24", "A, TTL 3600"),
                hop("load_balancer", "lb-legacy", "198.51.100.24:443"),
                hop("workload", "reports", "VM, layanan systemd"),
                hop("data", "warehouse", "PostgreSQL, read-only"),
            ],
        },
        Subdomain {
            id: 6,
            name: "staging.example.com",
            environment: "staging",
            status: "healthy",
            owner: "Web",
            checked_minutes_ago: 12,
            hops: vec![
                hop("dns", "203.0.113.8", "A, TTL 60"),
                hop("ingress", "gateway-staging", "Host staging.example.com, path /"),
                hop("workload", "web", "Deployment, 1 replika"),
                hop("data", "redis-staging", "Redis, 1 node"),
            ],
        },
        Subdomain {
            id: 7,
            name: "api.staging.example.com",
            environment: "staging",
            status: "degraded",
            owner: "Platform",
            checked_minutes_ago: 9,
            hops: vec![
                hop("dns", "203.0.113.8", "A, TTL 60"),
                hop("ingress", "gateway-staging", "Host api.staging.example.com, path /"),
                hop("workload", "api", "Deployment, 1 replika"),
                hop("data", "postgres-staging", "PostgreSQL, primary"),
            ],
        },
    ]
}
