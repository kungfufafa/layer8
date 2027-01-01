import { describe, expect, it } from 'vite-plus/test';

import {
    buildPathPreview,
    createInitialState,
    type DuplicateDraft,
    effectiveDnsTarget,
    effectiveServiceName,
    errorsByStep,
    firstErrorStep,
    stepOfError,
    toPathPayload,
    WIZARD_STEPS,
    type WizardOptions,
} from '@/lib/path-wizard';

const sampleOptions: WizardOptions = {
    subdomains: [{ id: 1, hostname: 'lama.contoh.id', lifecycle: 'active', project_ids: [10] }],
    dns_records: [{ id: 2, subdomain_id: 1, record_type: 'A', target: '198.51.100.10', proxied: false }],
    ips: [{ id: 3, address: '198.51.100.10', network_id: 20, exposure: 'public' }],
    hops: [{ id: 4, name: 'nginx-prod', category: 'proxy', kind: 'nginx', tls_mode: 'terminate' }],
    listeners: [{ id: 5, hop_id: 4, ip_id: 3, port: 443, protocol: 'tcp' }],
    servers: [{ id: 6, name: 'vm-prod-1', category: 'host', kind: '', host_type: 'vps', environment_id: 30 }],
    apps: [{ id: 7, service_name: 'lama.contoh.id', framework_kind: 'laravel', tier: 2 }],
    deployments: [{ id: 8, app_id: 7, environment_id: 30, location: null }],
    workloads: [
        {
            id: 9,
            deployment_id: 8,
            app_id: 7,
            environment_id: 30,
            label: 'lama.contoh.id (web)',
            role: 'web',
            runtime_kind: 'php',
            listen_port: 8080,
            server_ids: [6],
        },
    ],
    environments: [{ id: 30, name: 'Production', class: 'prod' }],
    projects: [{ id: 10, name: 'Portal', client_id: 100 }],
    networks: [{ id: 20, name: 'Publik', cidr: '198.51.100.0/24' }],
};

describe('path wizard state and helpers', () => {
    it('keeps the 6 steps in the required sequential order', () => {
        expect(WIZARD_STEPS.map((step) => step.key)).toEqual(['subdomain', 'dns', 'ip', 'hop', 'server', 'app']);
    });

    it('auto-fills single allowed project for scoped editors and defaults environment to prod', () => {
        const state = createInitialState(sampleOptions, null, true);

        expect(state.project_id).toBe(10);
        expect(state.app.environment_id).toBe(30);
        expect(state.subdomain.mode).toBe('new');
        expect(state.hop.hops).toHaveLength(1);
    });

    it('auto-syncs DNS target from IP and service name from subdomain until manually edited', () => {
        const state = createInitialState(sampleOptions, null, false);
        state.subdomain.hostname = 'api.contoh.id';
        state.ip.address = '198.51.100.50';

        expect(effectiveDnsTarget(state, sampleOptions)).toBe('198.51.100.50');
        expect(effectiveServiceName(state, sampleOptions)).toBe('api.contoh.id');

        state.dns.target = '198.51.100.99';
        state.dns.targetTouched = true;
        state.app.service_name = 'custom-service';
        state.app.serviceNameTouched = true;

        expect(effectiveDnsTarget(state, sampleOptions)).toBe('198.51.100.99');
        expect(effectiveServiceName(state, sampleOptions)).toBe('custom-service');
    });

    it('preserves entered values when switching modes back and forth and omits skipped step fields in payload', () => {
        const state = createInitialState(sampleOptions, null, false);
        state.subdomain.hostname = 'app.contoh.id';
        state.ip.address = '198.51.100.11';
        state.ip.mode = 'skip';

        expect(state.ip.address).toBe('198.51.100.11');

        const payload = toPathPayload(state, sampleOptions);
        expect(payload.ip).toEqual({ mode: 'skip' });

        const preview = buildPathPreview(state, sampleOptions);
        expect(preview.status).toBe('incomplete');
        expect(preview.nodes.find((node) => node.step === 'ip')?.status).toBe('skipped');
        expect(preview.missingNotes.some((note) => note.includes('Tanpa IP'))).toBe(true);
    });

    it('hydrates duplicate draft with empty subdomain and shared infra defaulting to existing', () => {
        const duplicate: DuplicateDraft = {
            source_id: 1,
            source_hostname: 'lama.contoh.id',
            project_id: 10,
            subdomain: { mode: 'new', hostname: '', lifecycle: 'active', notes: null },
            dns: { mode: 'new', record_type: 'A', target: '198.51.100.10', proxied: true },
            ip: { mode: 'existing', ip_id: 3, address: '', network_id: 20, exposure: 'public' },
            hop: {
                mode: 'existing',
                hops: [
                    {
                        mode: 'existing',
                        hop_id: 4,
                        listener_id: 5,
                        name: '',
                        category: 'proxy',
                        kind: 'nginx',
                        tls_mode: 'terminate',
                        port: 443,
                        protocol: 'tcp',
                        match_path: '/v1',
                        target_port: 8080,
                        runs_on_server: true,
                    },
                ],
            },
            server: {
                mode: 'existing',
                compute_node_id: 6,
                name: '',
                category: 'host',
                host_type: 'vps',
                environment_id: 30,
                ownership: 'self_owned',
                site: 'Jakarta',
            },
            app: {
                mode: 'new',
                workload_id: 9,
                source_app_id: 7,
                service_name: '',
                framework_kind: 'laravel',
                tier: 2,
                environment_id: 30,
                role: 'web',
                runtime_kind: 'php',
                listen_port: 8080,
            },
        };

        const state = createInitialState(sampleOptions, duplicate, false);

        expect(state.subdomain.mode).toBe('new');
        expect(state.subdomain.hostname).toBe('');
        expect(state.dns.mode).toBe('new');
        expect(state.dns.proxied).toBe('true');
        expect(state.ip.mode).toBe('existing');
        expect(state.ip.ip_id).toBe(3);
        expect(state.ip.network_id).toBe(20);
        expect(state.hop.mode).toBe('existing');
        expect(state.hop.hops[0].hop_id).toBe(4);
        expect(state.hop.hops[0].listener_id).toBe(5);
        expect(state.hop.hops[0].match_path).toBe('/v1');
        expect(state.server.mode).toBe('existing');
        expect(state.server.compute_node_id).toBe(6);
        expect(state.app.mode).toBe('new');
        expect(state.app.workload_id).toBe(9);
        expect(state.app.listen_port).toBe('8080');

        state.subdomain.hostname = 'baru.contoh.id';
        const preview = buildPathPreview(state, sampleOptions);
        expect(preview.status).toBe('complete');
        expect(preview.reusedCount).toBe(3);
        expect(preview.newCount).toBe(3);
    });

    it('maps server validation errors to the exact wizard step', () => {
        expect(stepOfError('project_id')).toBe('subdomain');
        expect(stepOfError('subdomain.hostname')).toBe('subdomain');
        expect(stepOfError('dns.target')).toBe('dns');
        expect(stepOfError('ip.address')).toBe('ip');
        expect(stepOfError('hop.hops.0.match_path')).toBe('hop');
        expect(stepOfError('server.recorded_public_ip')).toBe('server');
        expect(stepOfError('app.environment_id')).toBe('app');

        const errors = {
            'hop.hops.0.match_path': 'Harus diawali /',
            'app.environment_id': 'Wajib diisi',
        };
        const grouped = errorsByStep(errors);
        expect(grouped.hop['hop.hops.0.match_path']).toBe('Harus diawali /');
        expect(grouped.app['app.environment_id']).toBe('Wajib diisi');
        expect(firstErrorStep(errors)).toBe('hop');
    });
});
