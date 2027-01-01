import type { MailRoute } from '@/types/mail';
import type { Monitor } from '@/types/monitors';

export type Lifecycle = 'planned' | 'active' | 'deprecated' | 'decommissioned';

export type EntityType =
    | 'domain'
    | 'subdomain'
    | 'dns_record'
    | 'ip'
    | 'network'
    | 'hop'
    | 'hop_listener'
    | 'hop_rule'
    | 'certificate'
    | 'compute_node'
    | 'app'
    | 'deployment'
    | 'workload'
    | 'data_store'
    | 'data_resource'
    | 'external_service'
    | 'policy'
    | 'provider'
    | 'subscription'
    | 'client'
    | 'project'
    | 'environment'
    | 'team'
    | 'person';

export type RelationType =
    | 'runs_on'
    | 'replica_of'
    | 'binds_to'
    | 'depends_on'
    | 'assigned_to'
    | 'owned_by'
    | 'registered_at'
    | 'dns_hosted_at'
    | 'hosted_at'
    | 'mail_at'
    | 'covers'
    | 'belongs_to_project';

export interface EntityKey {
    entity_type: EntityType;
    id: number;
}

export interface Listing extends EntityKey {
    label: string;
    lifecycle: Lifecycle | null;
    projects: number[];
    client_id: number | null;
    tags?: string;
}

/** What a bulk action needs to know about each item that it acts on. */
export interface Picked {
    id: number;
    label: string;
    confirmed: boolean;
    /** The account where a DNS record could be deleted too. */
    dns_host: string | null;
}

export interface LinkTarget extends EntityKey {
    share_pct: string | null;
    strength: string | null;
    dns_url: string | null;
}

export interface Connection {
    via: string;
    outgoing: boolean;
    entity: EntityKey;
}

export type Value = string | number | boolean | null;

export interface Item {
    id: number;
    label: string;
    values: { lifecycle: Lifecycle; tags: string; notes: string; attributes: Record<string, Value> } & Record<
        string,
        unknown
    >;
    links: Partial<Record<RelationType, LinkTarget[]>>;
    /** How many links go to items of another client, which aren't shown. */
    hidden_links: Partial<Record<RelationType, number>>;
    /** Whether the person may change or delete it, which they may not when another client uses it too. */
    changeable: boolean;
    not_applicable: string[];
    related: Connection[];
    projects: { ids: number[]; inherited: boolean };
    facts: Facts | null;
    /** When a provider last reported this exactly as it's recorded. */
    confirmed: { source: string; at: string } | null;
    /** Who made sure last that this is still recorded right. */
    checked: { by: string; at: string } | null;
    relations: { id: number; rel_type: RelationType; to: EntityKey; last_verified: string | null }[];
}

export interface Facts {
    trace?: Trace | null;
    care?: DomainCare | null;
    price?: string | null;
    billing?: Billing;
    coverage?: Coverage;
    subscriptions?: EntityKey[];
    cost?: Cost;
    specs?: KnownSpecs | null;
    connection?: ServerConnection | null;
    monitor?: Monitor | null;
    mail?: MailRoute | null;
    tunnel?: Tunnel | null;
    expiry?: CertificateExpiry;
}

/** When a certificate expires, by the monitor that sees it or else by what was recorded. */
export interface CertificateExpiry {
    expires_on: string | null;
    days_left: number | null;
    bucket: ExpiryBucket;
    /** The subdomain whose monitor reads the certificate itself, so its date counts. */
    watched_by: EntityKey | null;
}

export type TunnelStatus = 'healthy' | 'degraded' | 'down' | 'inactive' | 'unknown';

/** A connection that a server keeps open to Cloudflare, as Cloudflare sees it. */
export interface Tunnel {
    status: TunnelStatus;
    connectors: { address: string | null; version: string | null; places: string[] }[];
    /** Where its requests go, or null when only the server that it runs on knows. */
    ingress: { hostname: string | null; path: string | null; service: string }[] | null;
    is_private_network: boolean;
}

/** What a server has, as far as it's known, with sizes in bytes. */
export interface Specs {
    is_running: boolean | null;
    cpus: number | null;
    memory: number | null;
    memory_used: number | null;
    disks: { mount: string | null; size: number; used: number | null }[];
    system: string | null;
    started_at: string | null;
    addresses: string[];
}

export interface KnownSpecs extends Specs {
    source: string;
    at: string;
}

export type SyncFailure = 'unauthorized' | 'unreachable' | 'untrusted' | 'unexpected';

export interface ServerDiscovery {
    scanned: boolean;
    proxies: { program: string }[];
    workloads: unknown[];
    stores: unknown[];
}

export interface ServerConnection {
    id: number;
    compute_node_id: number;
    host: string;
    port: number;
    username: string;
    specs: Specs;
    discovery?: ServerDiscovery;
    read_at: string | null;
    failure: SyncFailure | null;
}

export type StepKind = 'dns' | 'ip' | 'hop' | 'workload' | 'server' | 'hosting';
export type PathStatus = 'complete' | 'incomplete' | 'error' | 'no_dns';
export type StepNote =
    | 'dns_unknown'
    | 'cname_outside_inventory'
    | 'cname_loop'
    | 'ip_not_in_inventory'
    | 'ip_unclear'
    | 'no_listener'
    | 'no_matching_rule'
    | 'rule_without_target'
    | 'hop_loop'
    | 'route_unknown'
    | 'server_unknown'
    | 'tunnel_unknown'
    | 'tunnel_rules_unknown'
    | 'tunnel_host_unknown'
    | 'forward_target_unknown';

export interface Step {
    kind: StepKind;
    status: 'ok' | 'unknown' | 'problem';
    label: string;
    detail: string | null;
    entity: EntityKey | null;
    note: StepNote | null;
}

export interface Trace {
    status: PathStatus;
    steps: Step[];
    environment: string | null;
    /** The other workloads that requests are spread over. */
    others: EntityKey[];
    data: EntityKey[];
    subscriptions: EntityKey[];
    findings: Problem[];
}

export interface DomainCare {
    registrar: string | null;
    dns_host: string | null;
    hosting: string | null;
    mail: string | null;
    registered_on: string | null;
    expires_on: string | null;
    auto_renew: boolean | null;
    renewal_url: string | null;
    dns_url: string | null;
    nameservers_match: boolean | null;
}

export type Coverage = 'self_owned' | 'covered' | 'inherited' | 'unknown';
export type ExpiryBucket = 'expired' | 'week' | 'month' | 'quarter' | 'later' | 'unknown' | 'not_applicable';

export interface Billing {
    monthly: string | null;
    days_left: number | null;
    bucket: ExpiryBucket;
    shares: { project_id: number; percent: string }[];
    needs_split: boolean;
}

export interface Cost {
    monthly: Record<string, string>;
    /** The subscriptions that aren't in the amounts, because what they cost in a month isn't filled in. */
    unpriced: number[];
    nearest_expiry: string | null;
}

export type Severity = 'error' | 'warning' | 'info';

export interface Problem {
    code: string;
    severity: Severity;
    entity: EntityKey;
    label: string;
    host: string | null;
    values: Record<string, Value>;
    /** Only true because of something of another client, which isn't named. */
    has_hidden_cause?: boolean;
    is_unchangeable?: boolean;
    runbook_url?: string | null;
    incident_url?: string | null;
}

/** What is wrong with something that isn't an item of the inventory: Layer8's own backups, or a place for backups. Only admins get these. */
export interface AdminProblem {
    code: 'backup_failed' | 'backup_copy_failed' | 'backup_overdue' | 'storage_unreachable' | 'storage_nearly_full';
    severity: Severity;
    /** What it's about, such as `layer8:self_backup` or `backup_destination:3`. */
    subject: string;
    label: string;
    values: Record<string, Value>;
}

export interface Kind {
    id: number;
    category: string;
    kind: string;
    label: string;
}

export type Source =
    | 'hostinger'
    | 'cloudflare'
    | 'proxmox'
    | 'cpanel'
    | 'whm'
    | 'digitalocean'
    | 'vultr'
    | 'linode'
    | 'hetzner'
    | 'contabo'
    | 'idcloudhost'
    | 'namecheap'
    | 'godaddy'
    | 'porkbun'
    | 'mikrotik'
    | 'opnsense'
    | 'pfsense'
    | 'coolify'
    | 'dokploy'
    | 'portainer'
    | 'kubernetes';
export type DifferenceKind = 'missing' | 'changed' | 'gone';

export interface Difference {
    key: string;
    /** The name of the linked account that reported it. */
    source: string;
    kind: DifferenceKind;
    entity_type: EntityType;
    entity: EntityKey | null;
    label: string;
    field: string | null;
    recorded: Value;
    observed: Value;
    ignored_id: number | null;
}

export type EdgePart = 'tunnels' | 'workers' | 'routes' | 'pages' | 'buckets' | 'databases' | 'namespaces';

export interface LinkedAccount {
    id: number;
    source: Source;
    name: string;
    address: string | null;
    provider: EntityKey | null;
    synced_at: string | null;
    failure: SyncFailure | null;
    domains: number;
    records: number;
    servers: number;
    subscriptions: number;
    tunnels: number;
    programs: number;
    resources: number;
    /** The ports that a router passes on, or `null` when it can't tell. */
    forwards: number | null;
    /** The rules of a router's firewall for requests from the internet, or `null` when they couldn't be read. */
    firewall_rules: number | null;
    apps: number;
    /** The rules of a router that don't lead one port to one server, such as a long range of ports. */
    left_out: number;
    /** What its token isn't allowed to read. */
    unread: EdgePart[];
}

export type ChangeAction =
    | 'create'
    | 'update'
    | 'publish'
    | 'delete'
    | 'restore'
    | 'assign_project'
    | 'apply_template'
    | 'revert'
    | 'verify'
    | 'grant'
    | 'revoke'
    | 'upload'
    | 'copy';

/** Something outside the inventory that a change can be about. */
export type SubjectType = 'storage' | 'user' | 'relation' | 'channel';

export interface FieldChange {
    field: string;
    /** It looked like a secret, so neither value was kept. */
    hidden?: boolean;
    before: unknown;
    after: unknown;
}

export interface Change {
    id: number;
    entity_type: EntityType | null;
    entity_id: number | null;
    subject_type: SubjectType | null;
    subject_id: number | null;
    subject_name: string;
    action: ChangeAction;
    summary: string;
    changed_by: string;
    changed_at: string;
    diff: FieldChange[] | null;
    /** The import whose row the change saved, by its number and the name of its file. */
    imported_from: string | null;
    restored_at: string | null;
}
