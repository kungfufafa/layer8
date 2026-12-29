import {
    IconApps,
    IconBox,
    IconBuildingStore,
    IconCertificate,
    IconCloud,
    IconCreditCard,
    IconDatabase,
    IconEar,
    IconFolder,
    IconHierarchy2,
    IconNetwork,
    IconPlugConnected,
    IconRoute,
    IconRouter,
    IconServer2,
    IconShieldCheck,
    IconStack2,
    IconTable,
    IconUser,
    IconUsersGroup,
    IconVersions,
    IconWorld,
    IconWorldWww,
    IconAddressBook,
    type Icon as TablerIcon,
} from '@tabler/icons-react';

import type { EntityType, RelationType } from '@/types/inventory';

interface BaseField {
    /** The key in the saved data, with a dot for a nested one. */
    name: string;
    label: string;
    hint?: string;
    placeholder?: string;
    required?: boolean;
    /** Whether a blank value means that someone still has to find it out. */
    tracked?: boolean;
    /** Where the value is read from when it isn't stored under its name. */
    from?: string;
    initial?: string | boolean;
    showWhen?: [field: string, value: string];
}

export type Field = BaseField &
    (
        | { type: 'text' | 'textarea' | 'number' | 'date' | 'price' | 'yes_no' | 'active' | 'url' }
        | { type: 'choice'; choices: Record<string, string>; numeric?: boolean }
        | { type: 'kind' | 'kinds'; category: string }
        | { type: 'entity'; entity: EntityType }
        | { type: 'targets'; entities: EntityType[] }
    );

export interface LinkField {
    rel: RelationType;
    label: string;
    to: EntityType[];
    single?: boolean;
    tracked?: boolean;
    extra?: 'share_pct' | 'strength' | 'dns_url';
    hint?: string;
}

export interface EntityConfig {
    label: string;
    path: string;
    icon: TablerIcon;
    /** What this kind of entity is, for someone who sees the page for the first time. */
    description: string;
    fields: Field[];
    links: LinkField[];
    /** Fields and links to show in the table. */
    columns: string[];
    /** Kinds of entities that can be added from this one, with the field that points back. */
    children?: Partial<Record<EntityType, string>>;
    /** Other information that can be missing, and that can be marked as not applicable. */
    gaps?: Record<string, string>;
    /** The field that is enough to add one from inside another form. */
    quickAdd?: string;
}

const name = (placeholder: string): Field => ({
    name: 'name',
    label: 'Nama',
    type: 'text',
    required: true,
    placeholder,
});

const project: LinkField = {
    rel: 'belongs_to_project',
    label: 'Project',
    to: ['project'],
    tracked: true,
    hint: 'Kosongkan kalau ikut project induknya.',
};

const optionalProject: LinkField = { ...project, tracked: false };
const covers = { covers: 'Langganan' };
const publicAccess = { public_access: 'Akses dari internet' };

const exposures = { public: 'Publik', internal: 'Internal', partner: 'Partner' };
const hopCategories = { forwarding: 'Penerus (NAT, firewall)', proxy: 'Proxy' };
const tlsModes = {
    terminate: 'Dibuka di sini (terminate)',
    passthrough: 'Diteruskan apa adanya (passthrough)',
    reencrypt: 'Dibuka lalu dienkripsi lagi (reencrypt)',
};
const computeCategories = { host: 'Server', cluster: 'Cluster', managed_platform: 'Platform terkelola' };
const hostTypes = {
    vps: 'VPS',
    vm: 'VM',
    bare_metal: 'Server fisik',
    cloud_instance: 'Instance cloud',
    container_host: 'Host container',
};
const ownerships = { paid: 'Sewa', self_owned: 'Milik sendiri' };
const serviceKinds = {
    domain: 'Domain',
    vps: 'VPS',
    shared_hosting: 'Shared hosting',
    cloud_account: 'Akun cloud',
    cloud_resource: 'Resource cloud',
    dedicated: 'Dedicated server',
    colocation: 'Colocation',
    cdn: 'CDN',
    email: 'Email',
    certificate: 'Sertifikat',
    license: 'Lisensi',
    isp_link: 'Internet (ISP)',
    other: 'Lainnya',
};
export const billingCycles: Record<string, string> = {
    monthly: 'Bulanan',
    quarterly: 'Per 3 bulan',
    yearly: 'Tahunan',
    multi_year: 'Beberapa tahun',
    usage_based: 'Sesuai pemakaian',
    free: 'Gratis',
    one_time: 'Sekali bayar',
};
const recordTypes = Object.fromEntries(
    ['A', 'AAAA', 'CNAME', 'MX', 'TXT', 'NS', 'SRV', 'CAA'].map((type) => [type, type]),
);

export const entities: Record<EntityType, EntityConfig> = {
    domain: {
        label: 'Domain',
        path: '/domains',
        icon: IconWorldWww,
        description: 'Domain yang didaftarkan dan diperpanjang, misalnya example.co.id.',
        fields: [
            {
                name: 'name',
                label: 'Domain',
                type: 'text',
                required: true,
                placeholder: 'example.co.id',
                hint: 'Domain utamanya saja, tanpa subdomain.',
            },
            { name: 'renewal.starts_on', from: 'care.registered_on', label: 'Terdaftar sejak', type: 'date' },
            { name: 'renewal.expires_on', from: 'care.expires_on', label: 'Habis pada', type: 'date', tracked: true },
            {
                name: 'renewal.auto_renew',
                from: 'care.auto_renew',
                label: 'Perpanjang otomatis',
                type: 'yes_no',
                tracked: true,
            },
            { name: 'renewal.price', from: 'price', label: 'Harga per tahun (IDR)', type: 'price' },
            {
                name: 'renewal.renewal_url',
                from: 'care.renewal_url',
                label: 'Link perpanjang',
                type: 'url',
                placeholder: 'https://',
            },
            {
                name: 'nameservers',
                label: 'Nameserver',
                type: 'text',
                tracked: true,
                hint: 'Pisahkan dengan koma.',
                placeholder: 'ns1.example.com, ns2.example.com',
            },
            { name: 'owner', label: 'Pemilik akun', type: 'text' },
            { name: 'auto_renew_method', label: 'Cara perpanjang', type: 'text' },
            {
                name: 'runbook_url',
                label: 'Link runbook',
                type: 'url',
                placeholder: 'https://wiki.example.com/runbook',
                hint: 'Diawali http:// atau https://, tanpa username/password.',
            },
            {
                name: 'incident_url',
                label: 'Link insiden',
                type: 'url',
                placeholder: 'https://insiden.example.com/tiket',
                hint: 'Halaman tiket atau catatan insiden, tanpa username/password.',
            },
        ],
        links: [
            { rel: 'registered_at', label: 'Registrar', to: ['provider'], single: true, tracked: true },
            {
                rel: 'dns_hosted_at',
                label: 'DNS diatur di',
                to: ['provider'],
                single: true,
                tracked: true,
                extra: 'dns_url',
            },
            { rel: 'hosted_at', label: 'Hosting', to: ['provider'], single: true },
            {
                rel: 'mail_at',
                label: 'Kotak surat di',
                to: ['provider'],
                single: true,
                hint: 'Tempat email dibaca, misalnya Google Workspace. Rutenya ada di halaman Email.',
            },
            project,
        ],
        gaps: covers,
        columns: ['registered_at', 'dns_hosted_at', 'renewal.expires_on', 'belongs_to_project'],
    },
    subdomain: {
        label: 'Subdomain',
        path: '/subdomains',
        icon: IconWorld,
        description: 'Alamat yang dibuka pengguna, lengkap dengan jalurnya sampai ke server.',
        fields: [
            {
                name: 'hostname',
                label: 'Subdomain',
                type: 'text',
                required: true,
                placeholder: 'app.example.com',
                hint: 'Domain induknya dicari atau dibuat otomatis dari nama ini.',
            },
            {
                name: 'runbook_url',
                label: 'Link runbook',
                type: 'url',
                placeholder: 'https://wiki.example.com/runbook',
                hint: 'Diawali http:// atau https://, tanpa username/password.',
            },
            {
                name: 'incident_url',
                label: 'Link insiden',
                type: 'url',
                placeholder: 'https://insiden.example.com/tiket',
                hint: 'Halaman tiket atau catatan insiden, tanpa username/password.',
            },
        ],
        links: [project],
        columns: ['monitor', 'domain_id', 'path', 'belongs_to_project'],
        children: { dns_record: 'subdomain_id' },
    },
    dns_record: {
        label: 'DNS record',
        path: '/dns-records',
        icon: IconRoute,
        description: 'Ke mana sebuah subdomain diarahkan.',
        fields: [
            { name: 'subdomain_id', label: 'Subdomain', type: 'entity', entity: 'subdomain', required: true },
            { name: 'record_type', label: 'Jenis', type: 'choice', choices: recordTypes, required: true, initial: 'A' },
            {
                name: 'target',
                label: 'Target',
                type: 'text',
                required: true,
                placeholder: '192.0.2.10',
                hint: 'Alamat IP untuk A dan AAAA, nama domain untuk CNAME.',
            },
            { name: 'proxied', label: 'Lewat proxy Cloudflare', type: 'yes_no' },
        ],
        links: [],
        columns: ['subdomain_id', 'record_type', 'target'],
    },
    network: {
        label: 'Network',
        path: '/networks',
        icon: IconNetwork,
        description: 'Jaringan publik atau internal tempat alamat IP berada.',
        fields: [
            name('LAN server'),
            { name: 'cidr', label: 'CIDR', type: 'text', tracked: true, placeholder: '10.0.0.0/24' },
            { name: 'gateway', label: 'Gateway', type: 'text', placeholder: '10.0.0.1' },
            { name: 'vlan', label: 'VLAN', type: 'text' },
        ],
        links: [project],
        columns: ['cidr', 'gateway', 'belongs_to_project'],
        children: { ip: 'network_id' },
        quickAdd: 'name',
    },
    ip: {
        label: 'IP',
        path: '/ips',
        icon: IconPlugConnected,
        description: 'Alamat IP yang dipakai, publik maupun internal.',
        fields: [
            { name: 'address', label: 'Alamat IP', type: 'text', required: true, placeholder: '192.0.2.10' },
            { name: 'network_id', label: 'Network', type: 'entity', entity: 'network', tracked: true },
            { name: 'exposure', label: 'Bisa diakses dari', type: 'choice', choices: exposures, tracked: true },
        ],
        links: [optionalProject],
        columns: ['network_id', 'exposure', 'belongs_to_project'],
        children: { hop_listener: 'ip_id' },
        quickAdd: 'address',
    },
    hop: {
        label: 'Hop',
        path: '/hops',
        icon: IconRouter,
        description: 'Yang dilewati trafik sebelum sampai ke aplikasi: CDN, tunnel, NAT, proxy, atau load balancer.',
        fields: [
            name('proxy-production'),
            {
                name: 'category',
                label: 'Kategori',
                type: 'choice',
                choices: hopCategories,
                required: true,
                initial: 'proxy',
            },
            { name: 'kind', label: 'Jenis', type: 'kind', category: 'hop' },
            { name: 'tls_mode', label: 'HTTPS', type: 'choice', choices: tlsModes, tracked: true },
            {
                name: 'config_location',
                label: 'Lokasi konfigurasi',
                type: 'text',
                placeholder: '/etc/nginx/sites-enabled',
            },
            { name: 'managed_by', label: 'Dikelola oleh', type: 'text' },
            {
                name: 'runbook_url',
                label: 'Link runbook',
                type: 'url',
                placeholder: 'https://wiki.example.com/runbook',
                hint: 'Diawali http:// atau https://, tanpa username/password.',
            },
            {
                name: 'incident_url',
                label: 'Link insiden',
                type: 'url',
                placeholder: 'https://insiden.example.com/tiket',
                hint: 'Halaman tiket atau catatan insiden, tanpa username/password.',
            },
        ],
        links: [
            {
                rel: 'runs_on',
                label: 'Berjalan di',
                to: ['compute_node'],
                tracked: true,
                hint: 'Boleh lebih dari satu, misalnya sepasang mesin yang saling menggantikan.',
            },
            optionalProject,
        ],
        gaps: { encryption: 'Enkripsi ke aplikasi', standby: 'Cadangan' },
        columns: ['kind', 'tls_mode', 'runs_on'],
        children: { hop_listener: 'hop_id' },
    },
    hop_listener: {
        label: 'Listener',
        path: '/hop-listeners',
        icon: IconEar,
        description: 'IP dan port tempat sebuah hop menerima trafik.',
        fields: [
            { name: 'hop_id', label: 'Hop', type: 'entity', entity: 'hop', required: true },
            { name: 'ip_id', label: 'IP', type: 'entity', entity: 'ip', tracked: true },
            { name: 'port', label: 'Port', type: 'number', tracked: true, placeholder: '443' },
            {
                name: 'protocol',
                label: 'Protokol',
                type: 'choice',
                choices: { tcp: 'TCP', udp: 'UDP' },
                required: true,
                initial: 'tcp',
            },
        ],
        links: [],
        gaps: publicAccess,
        columns: ['hop_id', 'ip_id', 'port'],
        children: { hop_rule: 'listener_id', certificate: 'listener_id' },
    },
    hop_rule: {
        label: 'Aturan hop',
        path: '/hop-rules',
        icon: IconHierarchy2,
        description: 'Trafik untuk host tertentu diteruskan ke mana.',
        fields: [
            { name: 'listener_id', label: 'Listener', type: 'entity', entity: 'hop_listener', required: true },
            {
                name: 'match_host',
                label: 'Untuk host',
                type: 'text',
                placeholder: 'app.example.com',
                hint: 'Kosongkan kalau berlaku untuk semua host. Boleh *.example.com.',
            },
            { name: 'match_path', label: 'Untuk path', type: 'text', placeholder: '/api' },
            {
                name: 'target_workload_id',
                label: 'Teruskan ke workload',
                type: 'entity',
                entity: 'workload',
                hint: 'Wajib pilih workload atau hop, salah satu saja.',
            },
            { name: 'target_hop_id', label: 'Teruskan ke hop', type: 'entity', entity: 'hop' },
            { name: 'target_port', label: 'Port tujuan', type: 'number', placeholder: '8080' },
        ],
        links: [],
        columns: ['match_host', 'target_workload_id', 'target_hop_id', 'target_port'],
    },
    certificate: {
        label: 'Sertifikat',
        path: '/certificates',
        icon: IconCertificate,
        description: 'Sertifikat HTTPS yang dipasang di listener.',
        fields: [
            { name: 'listener_id', label: 'Listener', type: 'entity', entity: 'hop_listener', required: true },
            {
                name: 'hostnames',
                label: 'Untuk host',
                type: 'text',
                required: true,
                placeholder: 'example.com, *.example.com',
                hint: 'Pisahkan dengan koma.',
            },
            { name: 'issuer', label: 'Penerbit', type: 'text', tracked: true, placeholder: "Let's Encrypt" },
            { name: 'auto_renew', label: 'Perpanjang otomatis', type: 'yes_no', tracked: true },
            { name: 'auto_renew_method', label: 'Cara perpanjang', type: 'text', placeholder: 'certbot' },
            {
                name: 'expires_at',
                label: 'Habis pada',
                type: 'date',
                hint: 'Untuk sertifikat yang tidak dipantau monitor. Kalau dipantau, tanggal dari monitor yang dipakai.',
            },
        ],
        links: [project],
        gaps: covers,
        columns: ['listener_id', 'issuer', 'auto_renew', 'expires_at'],
    },
    environment: {
        label: 'Environment',
        path: '/environments',
        icon: IconVersions,
        description: 'Production, staging, dan lainnya.',
        fields: [
            name('Production'),
            {
                name: 'class',
                label: 'Kelas',
                type: 'choice',
                choices: { prod: 'Produksi', nonprod: 'Bukan produksi' },
                required: true,
                initial: 'nonprod',
            },
        ],
        links: [],
        columns: ['class'],
    },
    compute_node: {
        label: 'Server',
        path: '/compute-nodes',
        icon: IconServer2,
        description: 'Server, VM, VPS, atau platform tempat aplikasi berjalan.',
        fields: [
            name('vm-app-1'),
            {
                name: 'category',
                label: 'Kategori',
                type: 'choice',
                choices: computeCategories,
                required: true,
                initial: 'host',
            },
            { name: 'kind', label: 'Fungsi', type: 'kind', category: 'compute' },
            { name: 'host_type', label: 'Jenis host', type: 'choice', choices: hostTypes, tracked: true },
            { name: 'environment_id', label: 'Environment', type: 'entity', entity: 'environment', tracked: true },
            { name: 'ownership', label: 'Kepemilikan', type: 'choice', choices: ownerships, tracked: true },
            { name: 'provider_id', label: 'Provider', type: 'entity', entity: 'provider' },
            {
                name: 'provider_ref',
                label: 'ID di provider',
                type: 'text',
                hint: 'Terisi otomatis kalau servernya dibaca dari akun yang terhubung.',
            },
            { name: 'site', label: 'Lokasi sendiri', type: 'text', placeholder: 'Ruang server kantor' },
            { name: 'location', label: 'Region provider', type: 'text', placeholder: 'Jakarta' },
            {
                name: 'recorded_public_ip',
                from: 'attributes.recorded_public_ip',
                label: 'IP publik',
                type: 'text',
                placeholder: '192.0.2.10',
            },
            {
                name: 'runbook_url',
                label: 'Link runbook',
                type: 'url',
                placeholder: 'https://wiki.example.com/runbook',
                hint: 'Diawali http:// atau https://, tanpa username/password.',
            },
            {
                name: 'incident_url',
                label: 'Link insiden',
                type: 'url',
                placeholder: 'https://insiden.example.com/tiket',
                hint: 'Halaman tiket atau catatan insiden, tanpa username/password.',
            },
        ],
        links: [
            {
                rel: 'runs_on',
                label: 'Berjalan di',
                to: ['compute_node'],
                single: true,
                hint: 'Server induknya, misalnya hypervisor untuk sebuah VM.',
            },
            project,
        ],
        gaps: { ...covers, site: 'Lokasi' },
        columns: ['host_type', 'specs', 'environment_id', 'coverage', 'belongs_to_project'],
    },
    app: {
        label: 'Aplikasi',
        path: '/apps',
        icon: IconApps,
        description: 'Layanan yang dibuat atau dipakai, terlepas dari di mana ia dipasang.',
        fields: [
            {
                name: 'service_name',
                label: 'Nama layanan',
                type: 'text',
                required: true,
                placeholder: 'app.example.com',
                hint: 'Kalau sama dengan nama subdomain, keduanya otomatis terhubung.',
            },
            {
                name: 'tier',
                label: 'Tier',
                type: 'choice',
                choices: { 1: 'Tier 1 (paling penting)', 2: 'Tier 2', 3: 'Tier 3', 4: 'Tier 4', 5: 'Tier 5' },
                numeric: true,
                tracked: true,
            },
            { name: 'framework_kind', label: 'Framework', type: 'kind', category: 'framework' },
            { name: 'service_version', label: 'Versi', type: 'text' },
            {
                name: 'runbook_url',
                label: 'Link runbook',
                type: 'url',
                placeholder: 'https://wiki.example.com/runbook',
                hint: 'Diawali http:// atau https://, tanpa username/password.',
            },
            {
                name: 'incident_url',
                label: 'Link insiden',
                type: 'url',
                placeholder: 'https://insiden.example.com/tiket',
                hint: 'Halaman tiket atau catatan insiden, tanpa username/password.',
            },
        ],
        links: [project],
        columns: ['framework_kind', 'tier', 'belongs_to_project'],
        children: { deployment: 'app_id' },
    },
    deployment: {
        label: 'Deployment',
        path: '/deployments',
        icon: IconBox,
        description: 'Sebuah aplikasi yang dipasang di satu environment.',
        fields: [
            { name: 'app_id', label: 'Aplikasi', type: 'entity', entity: 'app', required: true },
            { name: 'environment_id', label: 'Environment', type: 'entity', entity: 'environment', required: true },
            {
                name: 'location',
                label: 'Lokasi',
                type: 'text',
                hint: 'Isi kalau aplikasi ini dipasang lebih dari sekali di environment yang sama.',
            },
        ],
        links: [
            { rel: 'owned_by', label: 'Tim pemilik', to: ['team'], tracked: true },
            { rel: 'assigned_to', label: 'PIC', to: ['person'], tracked: true },
            { rel: 'binds_to', label: 'Memakai data', to: ['data_resource'], tracked: true },
            {
                rel: 'depends_on',
                label: 'Bergantung pada',
                to: ['deployment', 'external_service'],
                extra: 'strength',
                hint: 'Centang "wajib" kalau tanpa itu aplikasinya mati.',
            },
            project,
        ],
        gaps: { workloads: 'Workload' },
        columns: ['environment_id', 'owned_by', 'assigned_to'],
        children: { workload: 'deployment_id' },
    },
    workload: {
        label: 'Workload',
        path: '/workloads',
        icon: IconStack2,
        description: 'Proses yang berjalan dari sebuah deployment, misalnya web atau worker.',
        fields: [
            { name: 'deployment_id', label: 'Deployment', type: 'entity', entity: 'deployment', required: true },
            {
                name: 'role',
                label: 'Peran',
                type: 'choice',
                choices: { web: 'Web', worker: 'Worker', scheduler: 'Scheduler' },
                required: true,
                initial: 'web',
            },
            { name: 'runtime_kind', label: 'Runtime', type: 'kind', category: 'runtime' },
            { name: 'listen_port', label: 'Port', type: 'number', tracked: true, placeholder: '8080' },
            { name: 'listen_address', label: 'Alamat listen', type: 'text', placeholder: '127.0.0.1' },
            { name: 'socket', label: 'Socket', type: 'text', placeholder: '/run/php/php-fpm.sock' },
            { name: 'instance_count', label: 'Jumlah instance', type: 'number', tracked: true },
            {
                name: 'min_instances',
                label: 'Batas bawah instance',
                type: 'number',
                hint: 'Isi batasnya kalau jumlah instance naik turun sendiri (autoscaling).',
            },
            { name: 'max_instances', label: 'Batas atas instance', type: 'number' },
            {
                name: 'runbook_url',
                label: 'Link runbook',
                type: 'url',
                placeholder: 'https://wiki.example.com/runbook',
                hint: 'Diawali http:// atau https://, tanpa username/password.',
            },
            {
                name: 'incident_url',
                label: 'Link insiden',
                type: 'url',
                placeholder: 'https://insiden.example.com/tiket',
                hint: 'Halaman tiket atau catatan insiden, tanpa username/password.',
            },
        ],
        links: [
            {
                rel: 'runs_on',
                label: 'Berjalan di',
                to: ['compute_node'],
                tracked: true,
                hint: 'Boleh lebih dari satu server atau cluster.',
            },
            { rel: 'binds_to', label: 'Memakai data', to: ['data_resource'] },
            project,
        ],
        gaps: { subdomain: 'Subdomain' },
        columns: ['runtime_kind', 'listen_port', 'runs_on'],
    },
    data_store: {
        label: 'Penyimpanan data',
        path: '/data-stores',
        icon: IconDatabase,
        description: 'Server database, cache, atau object storage, beserta backup-nya.',
        fields: [
            name('postgres-main'),
            { name: 'kind', label: 'Jenis', type: 'kind', category: 'data_store' },
            {
                name: 'backup_schedule',
                label: 'Jadwal backup',
                type: 'text',
                tracked: true,
                placeholder: 'Setiap hari 02.00',
            },
            { name: 'backup_target', label: 'Disimpan ke', type: 'text', tracked: true },
            { name: 'last_restore_test', label: 'Uji restore terakhir', type: 'date', tracked: true },
            {
                name: 'runbook_url',
                label: 'Link runbook',
                type: 'url',
                placeholder: 'https://wiki.example.com/runbook',
                hint: 'Diawali http:// atau https://, tanpa username/password.',
            },
            {
                name: 'incident_url',
                label: 'Link insiden',
                type: 'url',
                placeholder: 'https://insiden.example.com/tiket',
                hint: 'Halaman tiket atau catatan insiden, tanpa username/password.',
            },
        ],
        links: [
            {
                rel: 'runs_on',
                label: 'Berjalan di',
                to: ['compute_node'],
                hint: 'Servernya, atau beberapa kalau datanya tersebar.',
            },
            {
                rel: 'replica_of',
                label: 'Replika dari',
                to: ['data_store'],
                single: true,
                hint: 'Isi kalau ini salinan dari penyimpanan data lain.',
            },
            project,
        ],
        gaps: publicAccess,
        columns: ['kind', 'runs_on', 'backup_schedule', 'last_restore_test'],
        children: { data_resource: 'store_id' },
        quickAdd: 'name',
    },
    data_resource: {
        label: 'Database',
        path: '/data-resources',
        icon: IconTable,
        description: 'Database, bucket, atau antrean di dalam sebuah penyimpanan data.',
        fields: [
            { name: 'store_id', label: 'Penyimpanan data', type: 'entity', entity: 'data_store', required: true },
            name('portal_production'),
            {
                name: 'kind',
                label: 'Jenis',
                type: 'kind',
                category: 'data_resource',
                required: true,
                initial: 'database',
            },
        ],
        links: [optionalProject],
        columns: ['store_id', 'kind'],
    },
    external_service: {
        label: 'Layanan luar',
        path: '/external-services',
        icon: IconCloud,
        description: 'Layanan pihak lain yang dipakai aplikasi, misalnya pembayaran atau SMS.',
        fields: [name('Payment gateway'), { name: 'kind', label: 'Jenis', type: 'kind', category: 'external_service' }],
        links: [project],
        columns: ['kind', 'belongs_to_project'],
        quickAdd: 'name',
    },
    policy: {
        label: 'Kebijakan',
        path: '/policies',
        icon: IconShieldCheck,
        description: 'Aturan keamanan atau backup yang dipasang di server, hop, atau network.',
        fields: [
            name('SSH hanya dari VPN'),
            {
                name: 'category',
                label: 'Kategori',
                type: 'kind',
                category: 'policy',
                required: true,
                initial: 'firewall',
            },
            {
                name: 'targets',
                label: 'Dipasang di',
                type: 'targets',
                entities: ['compute_node', 'hop', 'network', 'data_store', 'app'],
            },
        ],
        links: [optionalProject],
        columns: ['category', 'targets'],
    },
    provider: {
        label: 'Provider',
        path: '/providers',
        icon: IconBuildingStore,
        description: 'Registrar, hosting, cloud, ISP, dan penyedia lain tempat Anda berlangganan.',
        fields: [
            name('Contoh Cloud'),
            { name: 'kinds', label: 'Menyediakan', type: 'kinds', category: 'provider' },
            { name: 'account_label', label: 'Akun', type: 'text', placeholder: 'Akun infrastruktur' },
            { name: 'manage_url', label: 'Link panel', type: 'url', tracked: true, placeholder: 'https://' },
            {
                name: 'access_how',
                label: 'Cara akses',
                type: 'text',
                hint: 'Tulis tempat menyimpan aksesnya, jangan password-nya.',
                placeholder: 'Di password manager, folder Infra',
            },
            {
                name: 'ns_hint',
                label: 'Akhiran nameserver',
                type: 'text',
                placeholder: 'ns.example.com',
                hint: 'Untuk mengecek nameserver domain sudah benar. Kalau ada beberapa, pisahkan dengan koma.',
            },
        ],
        links: [project],
        gaps: covers,
        columns: ['kinds', 'account_label'],
        children: { subscription: 'provider_id' },
        quickAdd: 'name',
    },
    subscription: {
        label: 'Langganan',
        path: '/subscriptions',
        icon: IconCreditCard,
        description: 'Semua yang dibayar berkala, kapan habisnya, dan dipakai untuk apa.',
        fields: [
            {
                name: 'plan_name',
                label: 'Nama paket',
                type: 'text',
                required: true,
                placeholder: 'VPS 4 GB',
            },
            {
                name: 'service_kind',
                label: 'Jenis layanan',
                type: 'choice',
                choices: serviceKinds,
                required: true,
                initial: 'other',
            },
            { name: 'provider_id', label: 'Provider', type: 'entity', entity: 'provider', tracked: true },
            { name: 'billing_cycle', label: 'Siklus bayar', type: 'choice', choices: billingCycles, tracked: true },
            {
                name: 'cycle_months',
                label: 'Lama siklus (bulan)',
                type: 'number',
                placeholder: '36',
                showWhen: ['billing_cycle', 'multi_year'],
            },
            {
                name: 'price',
                label: 'Harga per siklus',
                type: 'price',
                tracked: true,
                hint: 'Kalau bayarnya sesuai pemakaian, isi rata-rata tagihan sebulan.',
            },
            { name: 'currency', label: 'Mata uang', type: 'text', required: true, initial: 'IDR' },
            { name: 'starts_on', label: 'Mulai', type: 'date' },
            { name: 'expires_on', label: 'Habis pada', type: 'date', tracked: true },
            { name: 'auto_renew', label: 'Perpanjang otomatis', type: 'yes_no', tracked: true },
            { name: 'renewal_url', label: 'Link perpanjang', type: 'url', placeholder: 'https://' },
            {
                name: 'payment_method',
                label: 'Metode bayar',
                type: 'text',
                placeholder: 'Kartu kantor',
                hint: 'Label saja, tanpa nomor kartu.',
            },
            { name: 'provider_ref', label: 'Nomor pelanggan', type: 'text' },
            { name: 'owner', label: 'Penanggung jawab', type: 'text' },
        ],
        links: [
            {
                rel: 'covers',
                label: 'Untuk',
                to: ['domain', 'compute_node', 'network', 'certificate', 'external_service', 'provider'],
                tracked: true,
            },
            { ...project, extra: 'share_pct', hint: 'Isi persen kalau biayanya dibagi beberapa project.' },
        ],
        columns: ['provider_id', 'covers', 'price', 'expires_on'],
    },
    client: {
        label: 'Klien',
        path: '/clients',
        icon: IconAddressBook,
        description: 'Pemilik project. Biaya dan daftar aset bisa dilihat per klien.',
        fields: [name('Klien Contoh'), { name: 'contact_pic', label: 'Kontak', type: 'text', tracked: true }],
        links: [],
        columns: ['contact_pic', 'cost'],
        children: { project: 'client_id' },
        quickAdd: 'name',
    },
    project: {
        label: 'Project',
        path: '/projects',
        icon: IconFolder,
        description: 'Pengelompokan aset dan biaya di bawah satu klien.',
        fields: [
            { name: 'client_id', label: 'Klien', type: 'entity', entity: 'client', required: true },
            name('Portal'),
        ],
        links: [],
        columns: ['client_id', 'cost'],
    },
    team: {
        label: 'Tim',
        path: '/teams',
        icon: IconUsersGroup,
        description: 'Tim yang memiliki deployment.',
        fields: [name('Platform')],
        links: [],
        columns: [],
        quickAdd: 'name',
    },
    person: {
        label: 'Orang',
        path: '/people',
        icon: IconUser,
        description: 'Penanggung jawab (PIC) deployment.',
        fields: [name('Nama orang'), { name: 'active', label: 'Status', type: 'active', initial: true }],
        links: [],
        columns: ['active'],
        quickAdd: 'name',
    },
};

/** How a connection reads from the entity that points, and from the one that is pointed at. */
export const connections: Record<string, [outgoing: string, incoming: string]> = {
    domain_id: ['Domain', 'Subdomain'],
    subdomain_id: ['Subdomain', 'DNS record'],
    network_id: ['Network', 'IP di network ini'],
    ip_id: ['IP', 'Listener di IP ini'],
    hop_id: ['Hop', 'Listener'],
    listener_id: ['Listener', 'Aturan dan sertifikat'],
    target_hop_id: ['Diteruskan ke', 'Menerima trafik dari'],
    target_workload_id: ['Diteruskan ke', 'Menerima trafik dari'],
    app_id: ['Aplikasi', 'Deployment'],
    environment_id: ['Environment', 'Di environment ini'],
    deployment_id: ['Deployment', 'Workload'],
    store_id: ['Penyimpanan data', 'Database'],
    provider_id: ['Provider', 'Dari provider ini'],
    client_id: ['Klien', 'Project'],
    runs_on: ['Berjalan di', 'Menjalankan'],
    replica_of: ['Replika dari', 'Replikanya'],
    binds_to: ['Memakai data', 'Dipakai oleh'],
    depends_on: ['Bergantung pada', 'Dibutuhkan oleh'],
    assigned_to: ['PIC', 'PIC untuk'],
    owned_by: ['Tim pemilik', 'Memiliki'],
    registered_at: ['Registrar', 'Registrar untuk'],
    dns_hosted_at: ['DNS diatur di', 'Mengatur DNS untuk'],
    hosted_at: ['Hosting', 'Hosting untuk'],
    mail_at: ['Email', 'Email untuk'],
    covers: ['Untuk', 'Dibayar lewat'],
    belongs_to_project: ['Project', 'Milik project ini'],
    protects: ['Dipasang di', 'Dilindungi oleh'],
    target: ['Menunjuk ke', 'Ditunjuk oleh'],
};
