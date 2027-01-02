//! Who may do what. Admins may do everything, and everyone else may look at everything but a few
//! pages. Changes are only for admins unless they're listed below, so that nobody else can use a new
//! route until someone has decided who it's for.

use laravel::auth::Auth;
use laravel::http::{Method, Next, middleware};
use laravel::prelude::*;

use super::access::carries_input;
use crate::models::{Role, User};

/// What anyone may change: their own login, tokens, and calendar address, whether they still have to be shown
/// around, and their own chats with the AI, which only does for them what they may do themselves.
const OWN: [&str; 9] = [
    "/logout",
    "/onboarding",
    "/password",
    "/two-factor",
    "/two-factor/recovery-codes",
    "/api-tokens",
    "/calendar-feed",
    "/conversations",
    "/conversations/{conversation}/messages",
];

/// What editors may change besides: the inventory, and what Layer8 finds out about it. None of it
/// changes anything outside Layer8 or shows a login that Layer8 keeps.
const INVENTORY: [&str; 45] = [
    "/domains",
    "/subdomains",
    "/dns-records",
    "/networks",
    "/ips",
    "/hops",
    "/hop-listeners",
    "/hop-rules",
    "/certificates",
    "/compute-nodes",
    "/environments",
    "/apps",
    "/deployments",
    "/workloads",
    "/data-stores",
    "/data-resources",
    "/external-services",
    "/policies",
    "/clients",
    "/projects",
    "/providers",
    "/subscriptions",
    "/teams",
    "/people",
    "/project-assignments",
    "/deletions",
    "/changes/{change}/restoration",
    "/verifications",
    "/templates/{template}/applications",
    "/paths",
    "/imports",
    "/imports/{import}/check",
    "/imports/{import}/confirmation",
    "/syncs",
    "/applied-differences",
    "/ignored-differences",
    "/kept-records",
    "/mail-checks",
    "/zone-checks",
    "/monitors",
    "/monitors/{monitor}/pause",
    "/monitors/{monitor}/check",
    "/maintenance-windows",
    "/evaluations",
    "/findings/{finding}/dismissal",
];

/// What editors may change at a storage that an admin let them manage, which `authorize_storage` decides
/// for each storage, and the copies into one, which their handlers decide.
const STORAGE_FILES: [&str; 3] = [
    "/backup-destinations/{backup_destination}/files",
    "/storage-transfers",
    "/storage-transfers/{storage_transfer}/retry",
];

/// What only admins may open, although it's read: a backup holds a whole database, a login at Google
/// opens where backups are kept, and the people who can log in are managed there.
const ADMIN_PAGES: [&str; 4] = [
    "/backups/{backup}/files",
    "/backup-destinations/{backup_destination}/authorization",
    "/auth",
    "/users",
];

/// What viewers may not open, although it's read: a file to import or a wizard to add a path is only of use to someone who may save it.
const EDITOR_PAGES: [&str; 2] = ["/imports", "/paths"];

/// What a token may read, for scripts, Ansible, and Terraform: the inventory as its owner sees it. A
/// token opens no page and changes nothing, and a login opens none of these.
pub(super) const WITH_A_TOKEN: [&str; 8] = [
    "/api/v1/inventory",
    "/api/v1/problems",
    "/api/v1/topology",
    "/api/v1/renewals",
    "/api/v1/ansible",
    "/api/v1/terraform",
    "/api/v1/ssh-config",
    "/api/v1/prometheus-targets",
];

#[laravel::input]
struct PublishInput {
    #[serde(default)]
    publish: bool,
}

#[laravel::query]
struct PublishQuery {
    #[default]
    publish: bool,
}

/// Runs on every page, so that no group of routes can leave it out. Guests are left to `Authenticate`.
#[middleware]
pub async fn authorize_role(auth: Auth<User>, mut request: Request, next: Next) -> laravel::Result<Response> {
    let Some(user) = auth.user().await? else {
        return Ok(next.run(request).await);
    };
    let uri = request
        .current_route()
        .map(|route| route.uri().to_owned())
        .unwrap_or_default();
    let is_read = matches!(*request.method(), Method::GET | Method::HEAD);

    laravel::abort_unless(user.role.may(is_read, &uri), 403)?;

    // A form that changes the inventory may also change the provider, which only admins may...
    if !is_read && user.role != Role::Admin && asks_to_publish(&mut request).await? {
        laravel::abort!(403);
    }

    Ok(next.run(request).await)
}

impl Role {
    fn may(self, is_read: bool, uri: &str) -> bool {
        match self {
            Role::Admin => true,
            Role::Viewer if is_read && EDITOR_PAGES.iter().any(|page| is_under(uri, page)) => false,
            _ if is_read => !ADMIN_PAGES.iter().any(|page| is_under(uri, page)),
            Role::Editor => is_one_of(uri, &INVENTORY) || is_one_of(uri, &OWN) || is_one_of(uri, &STORAGE_FILES),
            Role::Viewer => is_one_of(uri, &OWN),
        }
    }
}

fn is_under(uri: &str, page: &str) -> bool {
    uri.strip_prefix(page)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Whether the route is one of these, or one of their resources by its id. What lies further below,
/// like `/domains/{domain}/renewal`, has to be listed by itself.
fn is_one_of(uri: &str, routes: &[&str]) -> bool {
    routes.iter().any(|route| {
        uri.strip_prefix(route).is_some_and(|rest| {
            rest.is_empty()
                || rest
                    .strip_prefix("/{")
                    .is_some_and(|id| id.ends_with('}') && !id.contains('/'))
        })
    })
}

/// Read the way that the forms read it, so that they can't publish what this doesn't see.
async fn asks_to_publish(request: &mut Request) -> laravel::Result<bool> {
    if request.query::<PublishQuery>().await?.publish {
        return Ok(true);
    }
    if !carries_input(request) {
        return Ok(false);
    }

    request.load_input().await?;

    Ok(request.parse::<PublishInput>()?.publish)
}
