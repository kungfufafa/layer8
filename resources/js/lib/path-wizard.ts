import type { Lifecycle } from '@/types/inventory';

export const WIZARD_STEPS = [
    {
        key: 'subdomain',
        number: 1,
        title: 'Subdomain',
        shortTitle: 'Subdomain',
        description: 'Alamat web yang dibuka pengguna, sekaligus project pemiliknya.',
        skipNote: 'Tanpa subdomain, jalur ini belum punya alamat web dan tidak muncul di daftar jalur Subdomain.',
    },
    {
        key: 'dns',
        number: 2,
        title: 'DNS',
        shortTitle: 'DNS',
        description: 'Record DNS yang mengarahkan subdomain ke IP atau nama lain.',
        skipNote: 'Tanpa DNS record, subdomain akan ditandai belum punya DNS di halaman Masalah.',
    },
    {
        key: 'ip',
        number: 3,
        title: 'IP',
        shortTitle: 'IP',
        description: 'Alamat IP publik atau internal yang menerima trafik.',
        skipNote: 'Tanpa IP, jalur berhenti di DNS dan akan muncul peringatan IP belum tercatat.',
    },
    {
        key: 'hop',
        number: 4,
        title: 'NAT / Hop / Proxy',
        shortTitle: 'Hop',
        description: 'Reverse proxy, NAT, firewall, atau load balancer yang meneruskan trafik.',
        skipNote: 'Tanpa hop/proxy, rute penerusan tidak dicatat sehingga jalur bisa berstatus belum lengkap.',
    },
    {
        key: 'server',
        number: 5,
        title: 'Server',
        shortTitle: 'Server',
        description: 'Server, VPS, VM, atau cluster tempat aplikasi berjalan.',
        skipNote: 'Tanpa server, workload akan muncul dengan peringatan belum tahu berjalan di mana.',
    },
    {
        key: 'app',
        number: 6,
        title: 'Aplikasi & Workload',
        shortTitle: 'Aplikasi',
        description: 'Aplikasi, deployment, dan workload yang memproses request.',
        skipNote: 'Tanpa aplikasi/workload, aturan penerusan hop belum punya tujuan dan jalur belum lengkap.',
    },
] as const;

export type WizardStepKey = (typeof WIZARD_STEPS)[number]['key'];
export type StepMode = 'existing' | 'new' | 'skip';

export interface WizardOptions {
    subdomains: { id: number; hostname: string; lifecycle: Lifecycle; project_ids: number[] }[];
    dns_records: { id: number; subdomain_id: number; record_type: string; target: string; proxied: boolean | null }[];
    ips: { id: number; address: string; network_id: number | null; exposure: string | null }[];
    hops: { id: number; name: string; category: string; kind: string; tls_mode: string | null }[];
    listeners: { id: number; hop_id: number; ip_id: number | null; port: number | null; protocol: string }[];
    servers: {
        id: number;
        name: string;
        category: string;
        kind: string;
        host_type: string | null;
        environment_id: number | null;
    }[];
    apps: { id: number; service_name: string; framework_kind: string | null; tier: number | null }[];
    deployments: { id: number; app_id: number; environment_id: number; location: string | null }[];
    workloads: {
        id: number;
        deployment_id: number;
        app_id: number | null;
        environment_id: number | null;
        label: string;
        role: string;
        runtime_kind: string;
        listen_port: number | null;
        server_ids: number[];
    }[];
    environments: { id: number; name: string; class: 'prod' | 'nonprod' }[];
    projects: { id: number; name: string; client_id: number }[];
    networks: { id: number; name: string; cidr: string | null }[];
}

export interface DuplicateDraft {
    source_id: number;
    source_hostname: string;
    project_id: number | null;
    subdomain: {
        mode: StepMode;
        hostname: string;
        lifecycle: Lifecycle;
        notes: string | null;
    };
    dns: {
        mode: StepMode;
        record_type?: string;
        target?: string;
        proxied?: boolean | null;
    };
    ip: {
        mode: StepMode;
        ip_id?: number | null;
        address?: string;
        network_id?: number | null;
        exposure?: string | null;
    };
    hop: {
        mode: StepMode;
        hops: {
            mode: 'existing' | 'new';
            hop_id?: number | null;
            listener_id?: number | null;
            ip_id?: number | null;
            name?: string;
            category?: string;
            kind?: string;
            tls_mode?: string | null;
            config_location?: string | null;
            managed_by?: string | null;
            port?: number | null;
            protocol?: string;
            match_path?: string | null;
            target_port?: number | null;
            runs_on_server?: boolean;
        }[];
    };
    server: {
        mode: StepMode;
        compute_node_id?: number | null;
        name?: string;
        category?: string;
        kind?: string;
        host_type?: string | null;
        environment_id?: number | null;
        ownership?: string | null;
        provider_id?: number | null;
        location?: string | null;
        site?: string | null;
        recorded_public_ip?: string | null;
    };
    app: {
        mode: StepMode;
        workload_id?: number | null;
        app_id?: number | null;
        source_app_id?: number | null;
        deployment_id?: number | null;
        service_name?: string;
        service_version?: string | null;
        tier?: number | null;
        framework_kind?: string | null;
        environment_id?: number | null;
        location?: string | null;
        role?: string;
        runtime_kind?: string;
        listen_address?: string | null;
        listen_port?: number | null;
        socket?: string | null;
        instance_count?: number | null;
        min_instances?: number | null;
        max_instances?: number | null;
    };
}

export interface HopEntryState {
    mode: 'existing' | 'new';
    hop_id: number | null;
    listener_id: number | null;
    create_listener: boolean;
    name: string;
    category: string;
    kind: string;
    tls_mode: string;
    config_location: string;
    managed_by: string;
    port: string;
    protocol: string;
    match_path: string;
    target_port: string;
    runs_on_server: boolean;
}

export interface PathWizardState {
    project_id: number | null;
    subdomain: {
        mode: StepMode;
        subdomain_id: number | null;
        hostname: string;
        lifecycle: Lifecycle;
        notes: string;
    };
    dns: {
        mode: StepMode;
        dns_record_id: number | null;
        record_type: string;
        target: string;
        targetTouched: boolean;
        proxied: '' | 'true' | 'false';
    };
    ip: {
        mode: StepMode;
        ip_id: number | null;
        address: string;
        network_id: number | null;
        exposure: string;
    };
    hop: {
        mode: StepMode;
        hops: HopEntryState[];
    };
    server: {
        mode: StepMode;
        compute_node_id: number | null;
        name: string;
        category: string;
        kind: string;
        host_type: string;
        environment_id: number | null;
        ownership: string;
        provider_id: number | null;
        location: string;
        site: string;
        recorded_public_ip: string;
    };
    app: {
        mode: StepMode;
        workload_id: number | null;
        use_existing_app: boolean;
        app_id: number | null;
        deployment_id: number | null;
        service_name: string;
        serviceNameTouched: boolean;
        service_version: string;
        tier: string;
        framework_kind: string;
        environment_id: number | null;
        location: string;
        role: string;
        runtime_kind: string;
        listen_address: string;
        listen_port: string;
        socket: string;
        instance_count: string;
        min_instances: string;
        max_instances: string;
    };
}

export function blankHopEntry(): HopEntryState {
    return {
        mode: 'new',
        hop_id: null,
        listener_id: null,
        create_listener: false,
        name: '',
        category: 'proxy',
        kind: '',
        tls_mode: 'terminate',
        config_location: '',
        managed_by: '',
        port: '443',
        protocol: 'tcp',
        match_path: '',
        target_port: '',
        runs_on_server: true,
    };
}

export function createInitialState(
    options: WizardOptions,
    duplicate: DuplicateDraft | null,
    requiresProject: boolean,
): PathWizardState {
    const defaultEnv =
        options.environments.find((env) => env.class === 'prod')?.id ?? options.environments[0]?.id ?? null;
    const defaultProject = requiresProject && options.projects.length === 1 ? options.projects[0].id : null;

    if (!duplicate) {
        return {
            project_id: defaultProject,
            subdomain: {
                mode: 'new',
                subdomain_id: null,
                hostname: '',
                lifecycle: 'active',
                notes: '',
            },
            dns: {
                mode: 'new',
                dns_record_id: null,
                record_type: 'A',
                target: '',
                targetTouched: false,
                proxied: '',
            },
            ip: {
                mode: 'new',
                ip_id: null,
                address: '',
                network_id: null,
                exposure: 'public',
            },
            hop: {
                mode: 'new',
                hops: [blankHopEntry()],
            },
            server: {
                mode: 'new',
                compute_node_id: null,
                name: '',
                category: 'host',
                kind: '',
                host_type: 'vps',
                environment_id: defaultEnv,
                ownership: 'self_owned',
                provider_id: null,
                location: '',
                site: '',
                recorded_public_ip: '',
            },
            app: {
                mode: 'new',
                workload_id: null,
                use_existing_app: false,
                app_id: null,
                deployment_id: null,
                service_name: '',
                serviceNameTouched: false,
                service_version: '',
                tier: '',
                framework_kind: '',
                environment_id: defaultEnv,
                location: '',
                role: 'web',
                runtime_kind: '',
                listen_address: '',
                listen_port: '8080',
                socket: '',
                instance_count: '',
                min_instances: '',
                max_instances: '',
            },
        };
    }

    const hops: HopEntryState[] =
        duplicate.hop.hops.length > 0
            ? duplicate.hop.hops.map((entry) => ({
                  mode: entry.mode,
                  hop_id: entry.hop_id ?? null,
                  listener_id: entry.listener_id ?? null,
                  create_listener: entry.mode === 'existing' && !entry.listener_id,
                  name: entry.name ?? '',
                  category: entry.category ?? 'proxy',
                  kind: entry.kind ?? '',
                  tls_mode: entry.tls_mode ?? 'terminate',
                  config_location: entry.config_location ?? '',
                  managed_by: entry.managed_by ?? '',
                  port: entry.port !== null && entry.port !== undefined ? String(entry.port) : '443',
                  protocol: entry.protocol ?? 'tcp',
                  match_path: entry.match_path ?? '',
                  target_port:
                      entry.target_port !== null && entry.target_port !== undefined ? String(entry.target_port) : '',
                  runs_on_server: Boolean(entry.runs_on_server),
              }))
            : [blankHopEntry()];

    const boolText = (value: boolean | null | undefined): '' | 'true' | 'false' =>
        value === true ? 'true' : value === false ? 'false' : '';

    return {
        project_id: duplicate.project_id ?? defaultProject,
        subdomain: {
            mode: 'new',
            subdomain_id: null,
            hostname: '',
            lifecycle: duplicate.subdomain.lifecycle ?? 'active',
            notes: '',
        },
        dns: {
            mode: duplicate.dns.mode,
            dns_record_id: null,
            record_type: duplicate.dns.record_type ?? 'A',
            target: duplicate.dns.target ?? '',
            targetTouched: Boolean(duplicate.dns.target && duplicate.dns.record_type === 'CNAME'),
            proxied: boolText(duplicate.dns.proxied),
        },
        ip: {
            mode: duplicate.ip.mode,
            ip_id: duplicate.ip.ip_id ?? null,
            address: duplicate.ip.address ?? '',
            network_id: duplicate.ip.network_id ?? null,
            exposure: duplicate.ip.exposure ?? 'public',
        },
        hop: {
            mode: duplicate.hop.mode,
            hops,
        },
        server: {
            mode: duplicate.server.mode,
            compute_node_id: duplicate.server.compute_node_id ?? null,
            name: duplicate.server.name ?? '',
            category: duplicate.server.category ?? 'host',
            kind: duplicate.server.kind ?? '',
            host_type: duplicate.server.host_type ?? 'vps',
            environment_id: duplicate.server.environment_id ?? defaultEnv,
            ownership: duplicate.server.ownership ?? 'self_owned',
            provider_id: duplicate.server.provider_id ?? null,
            location: duplicate.server.location ?? '',
            site: duplicate.server.site ?? '',
            recorded_public_ip: duplicate.server.recorded_public_ip ?? '',
        },
        app: {
            mode: duplicate.app.mode,
            workload_id: duplicate.app.workload_id ?? null,
            use_existing_app: false,
            app_id: duplicate.app.source_app_id ?? null,
            deployment_id: null,
            service_name: '',
            serviceNameTouched: false,
            service_version: duplicate.app.service_version ?? '',
            tier: duplicate.app.tier !== null && duplicate.app.tier !== undefined ? String(duplicate.app.tier) : '',
            framework_kind: duplicate.app.framework_kind ?? '',
            environment_id: duplicate.app.environment_id ?? defaultEnv,
            location: duplicate.app.location ?? '',
            role: duplicate.app.role ?? 'web',
            runtime_kind: duplicate.app.runtime_kind ?? '',
            listen_address: '',
            listen_port:
                duplicate.app.listen_port !== null && duplicate.app.listen_port !== undefined
                    ? String(duplicate.app.listen_port)
                    : '',
            socket: duplicate.app.socket ?? '',
            instance_count:
                duplicate.app.instance_count !== null && duplicate.app.instance_count !== undefined
                    ? String(duplicate.app.instance_count)
                    : '',
            min_instances:
                duplicate.app.min_instances !== null && duplicate.app.min_instances !== undefined
                    ? String(duplicate.app.min_instances)
                    : '',
            max_instances:
                duplicate.app.max_instances !== null && duplicate.app.max_instances !== undefined
                    ? String(duplicate.app.max_instances)
                    : '',
        },
    };
}

export function resolvedHostname(state: PathWizardState, options: WizardOptions): string {
    if (state.subdomain.mode === 'new') {
        return state.subdomain.hostname.trim().toLowerCase();
    }
    if (state.subdomain.mode === 'existing' && state.subdomain.subdomain_id) {
        return options.subdomains.find((item) => item.id === state.subdomain.subdomain_id)?.hostname ?? '';
    }
    return '';
}

export function resolvedIpAddress(state: PathWizardState, options: WizardOptions): string {
    if (state.ip.mode === 'new') {
        return state.ip.address.trim();
    }
    if (state.ip.mode === 'existing' && state.ip.ip_id) {
        return options.ips.find((item) => item.id === state.ip.ip_id)?.address ?? '';
    }
    return '';
}

export function effectiveDnsTarget(state: PathWizardState, options: WizardOptions): string {
    const manual = state.dns.target.trim();
    if (state.dns.targetTouched || manual) {
        return manual;
    }
    if (state.dns.record_type === 'A' || state.dns.record_type === 'AAAA') {
        return resolvedIpAddress(state, options);
    }
    return '';
}

export function effectiveServiceName(state: PathWizardState, options: WizardOptions): string {
    const manual = state.app.service_name.trim();
    if (state.app.serviceNameTouched || manual) {
        return manual;
    }
    return resolvedHostname(state, options);
}

const numberOrNull = (value: string): number | null => {
    const trimmed = value.trim();
    if (!trimmed) {
        return null;
    }
    const parsed = Number(trimmed);
    return Number.isFinite(parsed) ? parsed : null;
};

const textOrNull = (value: string): string | null => {
    const trimmed = value.trim();
    return trimmed ? trimmed : null;
};

export function toPathPayload(state: PathWizardState, options: WizardOptions): Record<string, unknown> {
    const proxied = state.dns.proxied === 'true' ? true : state.dns.proxied === 'false' ? false : null;

    return {
        project_id: state.project_id,
        subdomain:
            state.subdomain.mode === 'skip'
                ? { mode: 'skip' }
                : state.subdomain.mode === 'existing'
                  ? { mode: 'existing', subdomain_id: state.subdomain.subdomain_id }
                  : {
                        mode: 'new',
                        hostname: textOrNull(state.subdomain.hostname),
                        lifecycle: state.subdomain.lifecycle,
                        notes: textOrNull(state.subdomain.notes),
                    },
        dns:
            state.dns.mode === 'skip'
                ? { mode: 'skip' }
                : state.dns.mode === 'existing'
                  ? { mode: 'existing', dns_record_id: state.dns.dns_record_id }
                  : {
                        mode: 'new',
                        record_type: state.dns.record_type || 'A',
                        target: textOrNull(effectiveDnsTarget(state, options)),
                        proxied,
                    },
        ip:
            state.ip.mode === 'skip'
                ? { mode: 'skip' }
                : state.ip.mode === 'existing'
                  ? { mode: 'existing', ip_id: state.ip.ip_id }
                  : {
                        mode: 'new',
                        address: textOrNull(state.ip.address),
                        network_id: state.ip.network_id,
                        exposure: textOrNull(state.ip.exposure),
                    },
        hop:
            state.hop.mode === 'skip'
                ? { mode: 'skip', hops: [] }
                : {
                      mode: state.hop.mode,
                      hops: state.hop.hops.map((entry) =>
                          entry.mode === 'existing'
                              ? {
                                    mode: 'existing',
                                    hop_id: entry.hop_id,
                                    listener_id: entry.create_listener ? null : entry.listener_id,
                                    port: entry.create_listener ? numberOrNull(entry.port) : null,
                                    protocol: entry.create_listener ? entry.protocol || 'tcp' : null,
                                    match_path: textOrNull(entry.match_path),
                                    target_port: numberOrNull(entry.target_port),
                                }
                              : {
                                    mode: 'new',
                                    name: textOrNull(entry.name),
                                    category: entry.category || 'proxy',
                                    kind: textOrNull(entry.kind),
                                    tls_mode: textOrNull(entry.tls_mode),
                                    config_location: textOrNull(entry.config_location),
                                    managed_by: textOrNull(entry.managed_by),
                                    port: numberOrNull(entry.port),
                                    protocol: entry.protocol || 'tcp',
                                    match_path: textOrNull(entry.match_path),
                                    target_port: numberOrNull(entry.target_port),
                                    runs_on_server: entry.runs_on_server,
                                },
                      ),
                  },
        server:
            state.server.mode === 'skip'
                ? { mode: 'skip' }
                : state.server.mode === 'existing'
                  ? { mode: 'existing', compute_node_id: state.server.compute_node_id }
                  : {
                        mode: 'new',
                        name: textOrNull(state.server.name),
                        category: state.server.category || 'host',
                        kind: textOrNull(state.server.kind),
                        host_type: textOrNull(state.server.host_type),
                        environment_id: state.server.environment_id,
                        ownership: textOrNull(state.server.ownership),
                        provider_id: state.server.provider_id,
                        location: textOrNull(state.server.location),
                        site: textOrNull(state.server.site),
                        recorded_public_ip: textOrNull(state.server.recorded_public_ip),
                    },
        app:
            state.app.mode === 'skip'
                ? { mode: 'skip' }
                : state.app.mode === 'existing'
                  ? { mode: 'existing', workload_id: state.app.workload_id }
                  : {
                        mode: 'new',
                        app_id: state.app.use_existing_app ? state.app.app_id : null,
                        deployment_id: state.app.use_existing_app ? state.app.deployment_id : null,
                        service_name: state.app.use_existing_app
                            ? null
                            : textOrNull(effectiveServiceName(state, options)),
                        service_version: textOrNull(state.app.service_version),
                        tier: numberOrNull(state.app.tier),
                        framework_kind: textOrNull(state.app.framework_kind),
                        environment_id: state.app.environment_id,
                        location: textOrNull(state.app.location),
                        role: state.app.role || 'web',
                        runtime_kind: textOrNull(state.app.runtime_kind),
                        listen_address: textOrNull(state.app.listen_address),
                        listen_port: numberOrNull(state.app.listen_port),
                        socket: textOrNull(state.app.socket),
                        instance_count: numberOrNull(state.app.instance_count),
                        min_instances: numberOrNull(state.app.min_instances),
                        max_instances: numberOrNull(state.app.max_instances),
                    },
    };
}

export function stepOfError(field: string): WizardStepKey {
    const head = field.split('.')[0];
    if (head === 'dns') return 'dns';
    if (head === 'ip') return 'ip';
    if (head === 'hop') return 'hop';
    if (head === 'server') return 'server';
    if (head === 'app') return 'app';
    return 'subdomain';
}

export function errorsByStep(errors: Record<string, string>): Record<WizardStepKey, Record<string, string>> {
    const grouped: Record<WizardStepKey, Record<string, string>> = {
        subdomain: {},
        dns: {},
        ip: {},
        hop: {},
        server: {},
        app: {},
    };

    for (const [field, message] of Object.entries(errors)) {
        grouped[stepOfError(field)][field] = message;
    }

    return grouped;
}

export function firstErrorStep(errors: Record<string, string>): WizardStepKey | null {
    const grouped = errorsByStep(errors);
    for (const step of WIZARD_STEPS) {
        if (Object.keys(grouped[step.key]).length > 0) {
            return step.key;
        }
    }
    return null;
}

export interface PreviewNode {
    step: WizardStepKey;
    kindLabel: string;
    icon: string;
    status: 'existing' | 'new' | 'skipped' | 'empty';
    title: string;
    detail?: string;
    note?: string;
}

export interface PathPreview {
    status: 'complete' | 'incomplete' | 'no_dns';
    nodes: PreviewNode[];
    missingNotes: string[];
    newCount: number;
    reusedCount: number;
}

export function buildPathPreview(state: PathWizardState, options: WizardOptions): PathPreview {
    const nodes: PreviewNode[] = [];
    const missingNotes: string[] = [];
    let newCount = 0;
    let reusedCount = 0;

    const host = resolvedHostname(state, options);
    if (state.subdomain.mode === 'skip') {
        nodes.push({
            step: 'subdomain',
            kindLabel: 'Subdomain',
            icon: 'lucide:globe',
            status: 'skipped',
            title: 'Dilewati',
            note: WIZARD_STEPS[0].skipNote,
        });
        missingNotes.push(WIZARD_STEPS[0].skipNote);
    } else if (state.subdomain.mode === 'existing') {
        if (host) reusedCount += 1;
        nodes.push({
            step: 'subdomain',
            kindLabel: 'Subdomain',
            icon: 'lucide:globe',
            status: host ? 'existing' : 'empty',
            title: host || 'Pilih subdomain',
        });
    } else {
        if (host) newCount += 1;
        nodes.push({
            step: 'subdomain',
            kindLabel: 'Subdomain',
            icon: 'lucide:globe',
            status: host ? 'new' : 'empty',
            title: host || 'Isi nama subdomain',
        });
    }

    if (state.dns.mode === 'skip') {
        nodes.push({
            step: 'dns',
            kindLabel: 'DNS',
            icon: 'lucide:waypoints',
            status: 'skipped',
            title: 'Dilewati',
            note: WIZARD_STEPS[1].skipNote,
        });
        missingNotes.push(WIZARD_STEPS[1].skipNote);
    } else if (state.dns.mode === 'existing') {
        const record = options.dns_records.find((item) => item.id === state.dns.dns_record_id);
        if (record) reusedCount += 1;
        nodes.push({
            step: 'dns',
            kindLabel: 'DNS',
            icon: 'lucide:waypoints',
            status: record ? 'existing' : 'empty',
            title: record ? record.target : 'Pilih DNS record',
            detail: record ? `${record.record_type}${record.proxied ? ' · Proxy Cloudflare' : ''}` : undefined,
        });
    } else {
        const target = effectiveDnsTarget(state, options);
        if (target) newCount += 1;
        nodes.push({
            step: 'dns',
            kindLabel: 'DNS',
            icon: 'lucide:waypoints',
            status: target ? 'new' : 'empty',
            title: target || 'Isi target DNS',
            detail: `${state.dns.record_type || 'A'}${state.dns.proxied === 'true' ? ' · Proxy Cloudflare' : ''}`,
        });
    }

    const address = resolvedIpAddress(state, options);
    if (state.ip.mode === 'skip') {
        nodes.push({
            step: 'ip',
            kindLabel: 'IP',
            icon: 'lucide:ethernet-port',
            status: 'skipped',
            title: 'Dilewati',
            note: WIZARD_STEPS[2].skipNote,
        });
        missingNotes.push(WIZARD_STEPS[2].skipNote);
    } else if (state.ip.mode === 'existing') {
        const ip = options.ips.find((item) => item.id === state.ip.ip_id);
        const network = options.networks.find((item) => item.id === ip?.network_id);
        if (ip) reusedCount += 1;
        nodes.push({
            step: 'ip',
            kindLabel: 'IP',
            icon: 'lucide:ethernet-port',
            status: ip ? 'existing' : 'empty',
            title: ip?.address ?? 'Pilih alamat IP',
            detail: network?.name ?? undefined,
        });
    } else {
        const network = options.networks.find((item) => item.id === state.ip.network_id);
        if (address) newCount += 1;
        nodes.push({
            step: 'ip',
            kindLabel: 'IP',
            icon: 'lucide:ethernet-port',
            status: address ? 'new' : 'empty',
            title: address || 'Isi alamat IP',
            detail: network?.name ?? (state.ip.exposure === 'public' ? 'Publik' : undefined),
        });
    }

    if (state.hop.mode === 'skip' || state.hop.hops.length === 0) {
        nodes.push({
            step: 'hop',
            kindLabel: 'Hop',
            icon: 'lucide:split',
            status: 'skipped',
            title: 'Dilewati',
            note: WIZARD_STEPS[3].skipNote,
        });
        missingNotes.push(WIZARD_STEPS[3].skipNote);
    } else {
        for (const entry of state.hop.hops) {
            if (entry.mode === 'existing') {
                const hop = options.hops.find((item) => item.id === entry.hop_id);
                const listener = !entry.create_listener
                    ? options.listeners.find((item) => item.id === entry.listener_id)
                    : null;
                if (hop) reusedCount += 1;
                const port = listener?.port ?? (entry.create_listener && entry.port ? Number(entry.port) : null);
                nodes.push({
                    step: 'hop',
                    kindLabel: hop?.category === 'forwarding' ? 'NAT / Firewall' : 'Proxy / Hop',
                    icon: hop?.category === 'forwarding' ? 'lucide:router' : 'lucide:split',
                    status: hop ? 'existing' : 'empty',
                    title: hop?.name ?? 'Pilih hop',
                    detail:
                        [port ? `:${port}` : null, entry.match_path.trim() || null].filter(Boolean).join(' ') ||
                        undefined,
                });
            } else {
                const name = entry.name.trim();
                if (name) newCount += 1;
                nodes.push({
                    step: 'hop',
                    kindLabel: entry.category === 'forwarding' ? 'NAT / Firewall' : 'Proxy / Hop',
                    icon: entry.category === 'forwarding' ? 'lucide:router' : 'lucide:split',
                    status: name ? 'new' : 'empty',
                    title: name || 'Isi nama hop',
                    detail:
                        [entry.port ? `:${entry.port}` : null, entry.match_path.trim() || null]
                            .filter(Boolean)
                            .join(' ') || undefined,
                });
            }
        }
    }

    if (state.server.mode === 'skip') {
        nodes.push({
            step: 'server',
            kindLabel: 'Server',
            icon: 'lucide:server',
            status: 'skipped',
            title: 'Dilewati',
            note: WIZARD_STEPS[4].skipNote,
        });
        missingNotes.push(WIZARD_STEPS[4].skipNote);
    } else if (state.server.mode === 'existing') {
        const server = options.servers.find((item) => item.id === state.server.compute_node_id);
        if (server) reusedCount += 1;
        nodes.push({
            step: 'server',
            kindLabel: 'Server',
            icon: 'lucide:server',
            status: server ? 'existing' : 'empty',
            title: server?.name ?? 'Pilih server',
        });
    } else {
        const name = state.server.name.trim();
        if (name) newCount += 1;
        nodes.push({
            step: 'server',
            kindLabel: 'Server',
            icon: 'lucide:server',
            status: name ? 'new' : 'empty',
            title: name || 'Isi nama server',
            detail: state.server.site.trim() || state.server.location.trim() || undefined,
        });
    }

    if (state.app.mode === 'skip') {
        nodes.push({
            step: 'app',
            kindLabel: 'Aplikasi',
            icon: 'lucide:app-window',
            status: 'skipped',
            title: 'Dilewati',
            note: WIZARD_STEPS[5].skipNote,
        });
        missingNotes.push(WIZARD_STEPS[5].skipNote);
    } else if (state.app.mode === 'existing') {
        const workload = options.workloads.find((item) => item.id === state.app.workload_id);
        if (workload) reusedCount += 1;
        nodes.push({
            step: 'app',
            kindLabel: 'Workload',
            icon: 'lucide:app-window',
            status: workload ? 'existing' : 'empty',
            title: workload?.label ?? 'Pilih workload',
            detail: workload?.listen_port ? `${workload.role} :${workload.listen_port}` : workload?.role,
        });
    } else {
        const serviceName = state.app.use_existing_app
            ? (options.apps.find((item) => item.id === state.app.app_id)?.service_name ?? '')
            : effectiveServiceName(state, options);
        const envName = options.environments.find((item) => item.id === state.app.environment_id)?.name;
        if (serviceName) newCount += 1;
        nodes.push({
            step: 'app',
            kindLabel: 'Aplikasi',
            icon: 'lucide:app-window',
            status: serviceName ? 'new' : 'empty',
            title: serviceName || 'Isi nama aplikasi',
            detail: [envName, state.app.role || 'web', state.app.listen_port ? `:${state.app.listen_port}` : null]
                .filter(Boolean)
                .join(' · '),
        });
    }

    const overallStatus =
        state.dns.mode === 'skip'
            ? 'no_dns'
            : nodes.every((node) => node.status === 'existing' || node.status === 'new')
              ? 'complete'
              : 'incomplete';

    return {
        status: overallStatus,
        nodes,
        missingNotes,
        newCount,
        reusedCount,
    };
}
