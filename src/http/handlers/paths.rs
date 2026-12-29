use std::collections::{BTreeSet, HashMap};

use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::prelude::*;
use laravel::session::Session;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::actions::{PathWizardInput, create_path, duplicate_draft};
use crate::graph::Graph;
use crate::http::inventory::notify;
use crate::models::{Clearance, GraphKind, Subdomain};

#[laravel::query]
pub struct CreateOptions {
    pub from: Option<u64>,
}

pub async fn create(Query(options): Query<CreateOptions>) -> laravel::Result<Page> {
    let graph = Graph::visible().await?;
    let duplicate = match options.from {
        Some(id) => {
            let source = graph.find::<Subdomain>(id).ok_or_else(|| laravel::abort(404))?;
            Some(duplicate_draft(&graph, source))
        }
        None => None,
    };
    let kinds = GraphKind::query().order_by(GraphKind::label).get().await?;
    let requires_project = Clearance::current()?.limits.is_some();

    Ok(inertia::render(
        "Paths/Create",
        props! {
            "directory" => graph.directory(),
            kinds,
            "options" => wizard_options(&graph),
            duplicate,
            requires_project,
        },
    ))
}

pub async fn store(session: Session, mut request: Request) -> laravel::Result<Redirect> {
    request.load_input().await?;
    let raw: HashMap<String, Value> = request.parse()?;
    let Ok(input) = serde_json::from_value::<PathWizardInput>(Value::Object(raw.into_iter().collect())) else {
        invalid!(path => lang::get!("The given data was invalid."));
    };
    let created = create_path(&session, &input).await?;
    notify(&created.message)?;

    Ok(Redirect::to(created.redirect_to))
}

fn wizard_options(graph: &Graph) -> Value {
    let visible_projects: BTreeSet<u64> = graph.projects.iter().map(|project| project.id).collect();
    let subdomains: Vec<Value> = graph
        .subdomains
        .iter()
        .map(|subdomain| {
            let project_ids: Vec<u64> = graph
                .effective_projects(subdomain)
                .ids
                .into_iter()
                .filter(|id| visible_projects.contains(id))
                .collect();
            json!({
                "id": subdomain.id,
                "hostname": subdomain.hostname,
                "lifecycle": subdomain.lifecycle,
                "project_ids": project_ids,
            })
        })
        .collect();
    let dns_records: Vec<Value> = graph
        .dns_records
        .iter()
        .map(|record| {
            json!({
                "id": record.id,
                "subdomain_id": record.subdomain_id,
                "record_type": record.record_type,
                "target": record.target,
                "proxied": record.proxied,
            })
        })
        .collect();
    let ips: Vec<Value> = graph
        .ips
        .iter()
        .map(|ip| {
            json!({
                "id": ip.id,
                "address": ip.address,
                "network_id": ip.network_id,
                "exposure": ip.exposure,
            })
        })
        .collect();
    let hops: Vec<Value> = graph
        .hops
        .iter()
        .map(|hop| {
            json!({
                "id": hop.id,
                "name": hop.name,
                "category": hop.category,
                "kind": hop.kind,
                "tls_mode": hop.tls_mode,
            })
        })
        .collect();
    let listeners: Vec<Value> = graph
        .listeners
        .iter()
        .map(|listener| {
            json!({
                "id": listener.id,
                "hop_id": listener.hop_id,
                "ip_id": listener.ip_id,
                "port": listener.port,
                "protocol": listener.protocol,
            })
        })
        .collect();
    let servers: Vec<Value> = graph
        .compute_nodes
        .iter()
        .map(|server| {
            json!({
                "id": server.id,
                "name": server.name,
                "category": server.category,
                "kind": server.kind,
                "host_type": server.host_type,
                "environment_id": server.environment_id,
            })
        })
        .collect();
    let apps: Vec<Value> = graph
        .apps
        .iter()
        .map(|app| {
            json!({
                "id": app.id,
                "service_name": app.service_name,
                "framework_kind": app.framework_kind,
                "tier": app.tier,
            })
        })
        .collect();
    let deployments: Vec<Value> = graph
        .deployments
        .iter()
        .map(|deployment| {
            json!({
                "id": deployment.id,
                "app_id": deployment.app_id,
                "environment_id": deployment.environment_id,
                "location": deployment.location,
            })
        })
        .collect();
    let workloads: Vec<Value> = graph
        .workloads
        .iter()
        .map(|workload| {
            let deployment = graph
                .deployments
                .iter()
                .find(|deployment| deployment.id == workload.deployment_id);
            let server_ids: Vec<u64> = graph.hosts_of(workload).into_iter().map(|server| server.id).collect();
            json!({
                "id": workload.id,
                "deployment_id": workload.deployment_id,
                "app_id": deployment.map(|deployment| deployment.app_id),
                "environment_id": deployment.map(|deployment| deployment.environment_id),
                "label": graph.label(workload.into()),
                "role": workload.role,
                "runtime_kind": workload.runtime_kind,
                "listen_port": workload.listen_port,
                "server_ids": server_ids,
            })
        })
        .collect();
    let environments: Vec<Value> = graph
        .environments
        .iter()
        .map(|environment| {
            json!({
                "id": environment.id,
                "name": environment.name,
                "class": environment.class,
            })
        })
        .collect();
    let projects: Vec<Value> = graph
        .projects
        .iter()
        .map(|project| {
            json!({
                "id": project.id,
                "name": project.name,
                "client_id": project.client_id,
            })
        })
        .collect();
    let networks: Vec<Value> = graph
        .networks
        .iter()
        .map(|network| {
            json!({
                "id": network.id,
                "name": network.name,
                "cidr": network.cidr,
            })
        })
        .collect();

    json!({
        "subdomains": subdomains,
        "dns_records": dns_records,
        "ips": ips,
        "hops": hops,
        "listeners": listeners,
        "servers": servers,
        "apps": apps,
        "deployments": deployments,
        "workloads": workloads,
        "environments": environments,
        "projects": projects,
        "networks": networks,
    })
}
