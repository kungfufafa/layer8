use laravel::auth::{Authenticate, RedirectIfAuthenticated};
use laravel::prelude::*;
use laravel::routing::resource;

use crate::http::handlers::{
    apps, certificates, changes, clients, compute_nodes, data_resources, data_stores, deployments, dns_records,
    domains, environments, external_services, hop_listeners, hop_rules, hops, ips, kinds, login, networks, password,
    people, policies, problems, project_assignments, projects, providers, renewals, settings, subdomains,
    subscriptions, teams, templates, workloads,
};
use crate::http::middleware::{reject_secrets, remember_author};

pub fn routes(route: &mut Router) {
    route.redirect("/", "/subdomains");

    route.middleware(RedirectIfAuthenticated).group(|route| {
        route.get("/login", login::create);
        route.post("/login", login::store);
    });

    route.middleware(Authenticate).group(|route| {
        route.post("/logout", login::destroy);
        resource!(password).single();
    });

    route
        .middleware((Authenticate, remember_author, reject_secrets))
        .group(|route| {
            resource!(domains);
            resource!(subdomains);
            resource!(dns_records);
            resource!(networks);
            resource!(ips);
            resource!(hops);
            resource!(hop_listeners);
            resource!(hop_rules);
            resource!(certificates);
            resource!(compute_nodes);

            resource!(environments);
            resource!(apps);
            resource!(deployments);
            resource!(workloads);

            resource!(data_stores);
            resource!(data_resources);
            resource!(external_services);
            resource!(policies);

            resource!(clients);
            resource!(projects);
            resource!(providers);
            resource!(subscriptions);
            resource!(teams);
            resource!(people);

            resource!(project_assignments);
            resource!(problems);
            resource!(renewals);
            resource!(changes);
            resource!(changes::restoration).single();
            resource!(templates);
            resource!(templates::applications);
            resource!(settings).single();
            resource!(kinds);
        });

    route.fallback(async || laravel::abort(404));
}
