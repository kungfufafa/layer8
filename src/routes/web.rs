use laravel::auth::{Authenticate, RedirectIfAuthenticated};
use laravel::http::middleware::{LimitBody, Timeout};
use laravel::prelude::*;
use laravel::routing::{Action, resource};

use crate::http::handlers::{
    ai_connections, ai_models, api_tokens, applied_differences, apps, backup_destinations, backup_plans, backups,
    calendar_feed, certificates, changes, channel_tests, clients, compute_nodes, conversations, data_resources,
    data_stores, deletions, deployments, dns_records, domains, environments, evaluations, exports, external_services,
    file_plans, findings, home, hop_listeners, hop_rules, hops, ignored_differences, imports, ips, kept_records, kinds,
    linked_accounts, login, mail_checks, maintenance_windows, monitors, networks, notification_channels, onboarding,
    password, password_resets, paths, people, policies, problems, project_assignments, projects, providers,
    published_differences, rclone_installation, removed_storage_keys, renewals, self_backup_plan, self_backups,
    server_connections, settings, setup, storage_transfers, subdomains, subscriptions, syncs, teams, telegram_chats,
    telegram_messages, templates, topology, two_factor, two_factor_challenge, users, verifications, workloads,
    zone_checks, zone_edits,
};
use crate::http::middleware::{authorize_storage, reject_secrets, remember_author};
use crate::models::StorageAbility;

pub fn routes(route: &mut Router) {
    route.get("/setup", setup::create);
    route.post("/setup", setup::store);

    route.middleware(RedirectIfAuthenticated).group(|route| {
        route.get("/login", login::create);
        route.post("/login", login::store);
        route.get("/two-factor-challenge", two_factor_challenge::create);
        route.post("/two-factor-challenge", two_factor_challenge::store);
        route.get("/reset-password", password_resets::edit);
        route.put("/reset-password", password_resets::update);
    });

    route.middleware((Authenticate, remember_author)).group(|route| {
        route.post("/logout", login::destroy);
        resource!(password).single();
        resource!(two_factor).single();
        route.post("/two-factor/recovery-codes", two_factor::recovery_codes::store);
        resource!(calendar_feed).single();
        resource!(linked_accounts);
        resource!(backup_destinations).middleware_for([Action::Show], authorize_storage(StorageAbility::View));
        resource!(backup_destinations::files)
            .single()
            .middleware_for([Action::Show], authorize_storage(StorageAbility::View))
            .middleware_for(
                [Action::Store, Action::Destroy],
                authorize_storage(StorageAbility::Manage),
            )
            // An upload streams for as long as it takes, and deleting a large folder outlasts the usual limit.
            .middleware_for([Action::Store], (LimitBody::none(), Timeout::none()))
            .middleware_for([Action::Destroy], Timeout::after(10.minutes()));
        resource!(backup_destinations::names)
            .single()
            .middleware(authorize_storage(StorageAbility::Manage));
        resource!(backup_destinations::size)
            .single()
            .middleware(authorize_storage(StorageAbility::View));
        resource!(backup_destinations::folders)
            .single()
            .middleware(authorize_storage(StorageAbility::View));
        resource!(storage_transfers::{store, destroy});
        resource!(storage_transfers::retry).single();
        resource!(backup_destinations::access).single();
        route.get(
            "/backup-destinations/{backup_destination}/authorization",
            backup_destinations::authorization::create,
        );
        route.get(
            backup_destinations::authorization::GOOGLE_CALLBACK,
            backup_destinations::authorization::store,
        );
        route.get(
            backup_destinations::authorization::MICROSOFT_CALLBACK,
            backup_destinations::authorization::store,
        );
        route.post(
            "/backup-destinations/{backup_destination}/check",
            backup_destinations::check::store,
        );
        route.post(
            "/backup-destinations/{backup_destination}/host-key",
            backup_destinations::host_key::store,
        );
        resource!(backup_destinations::encryption).single();
        resource!(backup_destinations::key_disclosure).single();
        resource!(removed_storage_keys).single();
        resource!(rclone_installation).single();
        resource!(notification_channels);
        resource!(notification_channels::pause).single();
        resource!(telegram_chats);
        resource!(telegram_messages);
        resource!(channel_tests);
        resource!(ai_connections);
        resource!(ai_models);
        // Who gives or takes a storage is written down at it...
        resource!(users).middleware(remember_author);
        resource!(users::access).single().middleware(remember_author);
        resource!(users::calendar_feed).single();
        resource!(users::password_reset).single();
        resource!(users::two_factor).single();
    });

    route
        .middleware((Authenticate, remember_author, reject_secrets))
        .group(|route| {
            route.get("/", home::index);
            resource!(onboarding).single();
            route.post("/onboarding/records", onboarding::records::store);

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
            resource!(server_connections);

            resource!(environments);
            resource!(apps);
            resource!(deployments);
            resource!(workloads);

            resource!(data_stores);
            resource!(data_resources);
            resource!(external_services);
            resource!(policies);

            resource!(backups);
            resource!(backups::files);
            resource!(backups::restores);
            resource!(backups::test).single();
            resource!(backup_plans);
            resource!(file_plans);
            resource!(self_backup_plan).single();
            resource!(self_backups);

            resource!(api_tokens::{index, store});
            route.delete("/api-tokens/{api_token:id}", api_tokens::destroy);
            resource!(conversations);
            resource!(conversations::messages);
            resource!(evaluations);
            resource!(findings::dismissal).single();
            resource!(mail_checks);
            resource!(zone_checks);
            resource!(zone_edits);
            resource!(zone_edits::reversal).single();
            resource!(kept_records);
            resource!(monitors);
            resource!(monitors::pause).single();
            route
                .post("/monitors/{monitor}/check", monitors::check::store)
                .middleware(Timeout::after(2.minutes()));
            resource!(maintenance_windows);

            resource!(clients);
            resource!(projects);
            resource!(providers);
            resource!(subscriptions);
            resource!(teams);
            resource!(people);

            resource!(project_assignments);
            resource!(deletions);
            resource!(problems);
            resource!(renewals);
            resource!(syncs);
            resource!(applied_differences);
            resource!(published_differences);
            resource!(ignored_differences);
            resource!(changes);
            resource!(changes::restoration).single();
            resource!(verifications);
            resource!(templates);
            resource!(templates::applications);
            resource!(paths::{create, store});
            resource!(exports);
            resource!(imports);
            resource!(imports::check).single();
            resource!(imports::confirmation).single();
            resource!(settings).single();
            resource!(kinds);

            route.get("/topology", topology::index);
            route.get("/api/topology", topology::model::show);
            route.get("/api/topology/view", topology::view::show);
            route.get("/api/topology/mermaid", topology::mermaid::show);
        });

    route.fallback(async || laravel::abort(404));
}
