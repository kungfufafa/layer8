import type { Source } from '@/types/inventory';

/** What can be linked, in the order that it's offered. */
export const sourceGroups = [
    'Domain & DNS',
    'VPS & cloud',
    'Hosting & server sendiri',
    'Router',
    'Panel aplikasi',
] as const;

/** A part of what Layer8 needs to log in. */
interface Credential {
    label: string;
    example?: string;
    isSecret?: boolean;
}

/** What it takes to find a program that everyone runs at an address of their own. */
interface OwnServer {
    example: string;
    hint: string;
    /** Where to find the fingerprint of its certificate, which often isn't one that anyone vouches for. */
    certificate: { hint: string; command?: string };
}

interface SourceDetails {
    label: string;
    group: (typeof sourceGroups)[number];
    /** Other names that someone may search for. */
    aliases?: string[];
    /** In the order that Layer8 expects them, with a separator in between. */
    credentials: Credential[];
    separator?: string;
    /** Where the token is made. */
    tokenUrl?: string;
    /** Makes a token that can look at everything, and change nothing. */
    command?: { label: string; text: string; hint: string };
    /** How to get a token that is allowed to do what Layer8 needs. */
    permissions: string;
    server?: OwnServer;
}

const secret = (label: string): Credential => ({ label, isSecret: true });

const askForFingerprint = (port: number) => ({
    hint: 'Jalankan perintah ini di server itu sendiri, lalu bandingkan hasilnya.',
    command: `openssl s_client -connect localhost:${port} </dev/null 2>/dev/null | openssl x509 -noout -fingerprint -sha256`,
});

const cpanelCertificate = {
    hint: 'Kalau tadi yang diisi alamat IP atau nama domain Anda, kembali dan isi nama server dari penyedia hostingnya. Lanjutkan hanya kalau sidik jari ini memang milik server mereka.',
};

/** Opens the form for a token with the permissions already chosen. Cloudflare skips a key that it doesn't know. */
const cloudflareTokenUrl = `https://dash.cloudflare.com/profile/api-tokens?${new URLSearchParams({
    permissionGroupKeys: JSON.stringify([
        { key: 'zone', type: 'read' },
        { key: 'dns', type: 'edit' },
        { key: 'argotunnel', type: 'read' },
        { key: 'workers_routes', type: 'read' },
        { key: 'workers_scripts', type: 'read' },
        { key: 'page', type: 'read' },
        { key: 'workers_r2', type: 'read' },
        { key: 'd1', type: 'read' },
        { key: 'workers_kv_storage', type: 'read' },
    ]),
    accountId: '*',
    zoneId: 'all',
    name: 'Layer8',
})}`;

const proxmoxCommand = [
    'pveum user add layer8@pve',
    'pveum acl modify / --users layer8@pve --roles PVEAuditor',
    'pveum user token add layer8@pve baca --privsep 0',
].join(' && ');

const kubernetesCommand = `kubectl apply -f - <<'EOF'
apiVersion: v1
kind: ServiceAccount
metadata: {name: layer8, namespace: kube-system}
---
apiVersion: v1
kind: Secret
type: kubernetes.io/service-account-token
metadata:
  name: layer8
  namespace: kube-system
  annotations: {kubernetes.io/service-account.name: layer8}
---
apiVersion: rbac.authorization.k8s.io/v1
kind: ClusterRole
metadata: {name: layer8}
rules:
  - {apiGroups: [""], resources: [nodes, services], verbs: [get, list]}
  - {apiGroups: [apps], resources: [deployments, statefulsets], verbs: [get, list]}
  - {apiGroups: [networking.k8s.io], resources: [ingresses], verbs: [get, list]}
  - {apiGroups: [gateway.networking.k8s.io], resources: [gateways, httproutes], verbs: [get, list]}
---
apiVersion: rbac.authorization.k8s.io/v1
kind: ClusterRoleBinding
metadata: {name: layer8}
roleRef: {apiGroup: rbac.authorization.k8s.io, kind: ClusterRole, name: layer8}
subjects:
  - {kind: ServiceAccount, name: layer8, namespace: kube-system}
EOF
kubectl get secret layer8 -n kube-system -o jsonpath='{.data.token}' | base64 -d`;

export const isSource = (name: string | null): name is Source => name !== null && Object.hasOwn(sources, name);

export const sources: Record<Source, SourceDetails> = {
    cloudflare: {
        label: 'Cloudflare',
        group: 'Domain & DNS',
        credentials: [secret('Token API')],
        tokenUrl: cloudflareTokenUrl,
        permissions:
            'Di “Buat token”, izinnya sudah terpilih dan cuma DNS yang boleh diubah. Pastikan Cloudflare Tunnel (Read) ada di daftarnya, kalau tidak ada tambahkan sendiri.',
    },
    namecheap: {
        label: 'Namecheap',
        group: 'Domain & DNS',
        credentials: [
            { label: 'Username', example: 'namaakun' },
            secret('API key'),
            { label: 'IP server Layer8', example: '203.0.113.10' },
        ],
        tokenUrl: 'https://ap.www.namecheap.com/settings/tools/apiaccess/',
        permissions:
            'Nyalakan API Access, lalu daftarkan IP publik server Layer8 di Whitelisted IPs. DNS-nya cuma dibaca, mengubahnya tetap di Namecheap.',
    },
    godaddy: {
        label: 'GoDaddy',
        group: 'Domain & DNS',
        credentials: [secret('Personal access token')],
        tokenUrl: 'https://developer.godaddy.com/personal-access-token',
        permissions: 'Pilih scope domains.domain:read dan domains.dns:update. API key model lama tidak bisa dipakai.',
    },
    porkbun: {
        label: 'Porkbun',
        group: 'Domain & DNS',
        credentials: [{ label: 'API key', example: 'pk1_...' }, secret('Secret key')],
        tokenUrl: 'https://porkbun.com/account/api',
        permissions: 'Nyalakan juga API Access di pengaturan tiap domain, kalau tidak DNS-nya tidak terbaca.',
    },
    hostinger: {
        label: 'Hostinger',
        group: 'VPS & cloud',
        credentials: [secret('Token API')],
        tokenUrl: 'https://hpanel.hostinger.com/profile/api',
        permissions: 'Satu token berlaku untuk seluruh isi akun Hostinger itu.',
    },
    digitalocean: {
        label: 'DigitalOcean',
        group: 'VPS & cloud',
        credentials: [secret('Personal access token')],
        tokenUrl: 'https://cloud.digitalocean.com/account/api/tokens/new',
        permissions:
            'Pilih Custom Scopes: droplet (read), load_balancer (read), reserved_ip (read), dan domain (read, create, delete). Read Only juga bisa, tapi DNS-nya tidak bisa diubah dari sini.',
    },
    vultr: {
        label: 'Vultr',
        group: 'VPS & cloud',
        credentials: [secret('API key')],
        tokenUrl: 'https://my.vultr.com/settings/#settingsapi',
        permissions: 'Izinkan juga IP publik server Layer8 di Access Control, kalau tidak kuncinya ditolak.',
    },
    linode: {
        label: 'Linode',
        group: 'VPS & cloud',
        aliases: ['Akamai'],
        credentials: [secret('Personal access token')],
        tokenUrl: 'https://cloud.linode.com/profile/tokens',
        permissions:
            'Linodes, NodeBalancers, dan IPs cukup Read Only. Domains pilih Read/Write supaya DNS-nya bisa diubah dari sini.',
    },
    hetzner: {
        label: 'Hetzner',
        group: 'VPS & cloud',
        credentials: [secret('Token API')],
        tokenUrl: 'https://console.hetzner.com/projects',
        permissions:
            'Buka project-nya, lalu Security → API tokens, dan pilih Read & Write supaya DNS-nya bisa diubah. Tiap project punya token sendiri, jadi hubungkan satu per satu.',
    },
    contabo: {
        label: 'Contabo',
        group: 'VPS & cloud',
        credentials: [
            { label: 'Client ID', example: 'INT-12345678' },
            secret('Client secret'),
            { label: 'API user', example: 'nama@example.com' },
            secret('API password'),
        ],
        tokenUrl: 'https://my.contabo.com/api/details',
        permissions: 'Keempatnya ada di halaman API di Customer Control Panel.',
    },
    idcloudhost: {
        label: 'IDCloudHost',
        group: 'VPS & cloud',
        credentials: [secret('Token API')],
        tokenUrl: 'https://console.idcloudhost.com',
        permissions:
            'Buat token API di console-nya. Yang terbaca server, load balancer, dan floating IP, belum termasuk domain dan harga.',
    },
    proxmox: {
        label: 'Proxmox',
        group: 'Hosting & server sendiri',
        credentials: [{ label: 'ID token (full-tokenid)', example: 'layer8@pve!baca' }, secret('Isi token (value)')],
        separator: '=',
        command: {
            label: 'Perintah untuk Proxmox',
            text: proxmoxCommand,
            hint: 'Jalankan sekali di Shell salah satu node. Tokennya cuma bisa membaca.',
        },
        permissions: 'Cukup izin baca. Tempel “full-tokenid” dan “value” dari hasil perintah tadi.',
        server: {
            example: 'https://192.0.2.10:8006',
            hint: 'Yang biasa dibuka di browser.',
            certificate: {
                hint: 'Di Proxmox, klik node-nya, lalu System → Certificates, dan bandingkan dengan kolom Fingerprint.',
            },
        },
    },
    cpanel: {
        label: 'cPanel',
        group: 'Hosting & server sendiri',
        credentials: [{ label: 'Username cPanel', example: 'namaakun' }, secret('Token API')],
        permissions: 'Di cPanel, buka Manage API Tokens, lalu Create. Tokennya cuma muncul sekali.',
        server: {
            example: 'https://server.example.net:2083',
            hint: 'Alamat cPanel yang biasa dibuka di browser, cukup nama servernya.',
            certificate: cpanelCertificate,
        },
    },
    whm: {
        label: 'WHM',
        group: 'Hosting & server sendiri',
        aliases: ['cPanel'],
        credentials: [{ label: 'Username WHM', example: 'root' }, secret('Token API')],
        permissions:
            'Di WHM, buka Manage API Tokens, dan pastikan izin cpanel-api ikut dicentang. Satu token berlaku untuk semua akun cPanel di server itu.',
        server: {
            example: 'https://server.example.net:2087',
            hint: 'Alamat WHM yang biasa dibuka di browser, cukup nama servernya.',
            certificate: cpanelCertificate,
        },
    },
    mikrotik: {
        label: 'MikroTik',
        group: 'Router',
        aliases: ['RouterOS'],
        credentials: [{ label: 'Username', example: 'layer8' }, secret('Password')],
        permissions:
            'Butuh RouterOS 7. Buat user khusus, dengan group yang policy-nya read, api, dan rest-api, jadi cuma bisa membaca.',
        server: {
            example: 'https://192.168.88.1',
            hint: 'Alamat routernya. Nyalakan dulu www-ssl di IP → Services.',
            certificate: {
                hint: 'Di WinBox, buka System → Certificates, lalu bandingkan dengan Fingerprint sertifikat yang dipakai www-ssl. Titik dua dan huruf besarnya boleh berbeda.',
            },
        },
    },
    opnsense: {
        label: 'OPNsense',
        group: 'Router',
        credentials: [{ label: 'Key', example: 'dari file apikey.txt' }, secret('Secret')],
        permissions:
            'Buat API key di System → Access → Users, di user yang boleh membuka halaman Firewall dan Interfaces, termasuk Firewall: Rules untuk aturan firewall.',
        server: {
            example: 'https://192.168.1.1',
            hint: 'Yang biasa dibuka di browser.',
            certificate: askForFingerprint(443),
        },
    },
    pfsense: {
        label: 'pfSense',
        group: 'Router',
        credentials: [secret('API key')],
        permissions:
            'Butuh paket pfSense-pkg-RESTAPI. Setelah terpasang, buat kuncinya di System → REST API → Keys. Kalau user-nya bukan admin, beri juga izin api-v2-firewall-rules-get untuk aturan firewall dan api-v2-interface-groups-get untuk grup antarmuka.',
        server: {
            example: 'https://192.168.1.1',
            hint: 'Yang biasa dibuka di browser.',
            certificate: askForFingerprint(443),
        },
    },
    coolify: {
        label: 'Coolify',
        group: 'Panel aplikasi',
        credentials: [secret('Token API')],
        permissions: 'Nyalakan API di Settings, lalu buat tokennya di Keys & Tokens → API tokens. Cukup izin read.',
        server: {
            example: 'https://coolify.example.com',
            hint: 'Yang biasa dibuka di browser. Harus https, jadi pasang domainnya dulu kalau masih memakai IP dan port.',
            certificate: askForFingerprint(443),
        },
    },
    dokploy: {
        label: 'Dokploy',
        group: 'Panel aplikasi',
        credentials: [secret('API key')],
        permissions: 'Buat kuncinya di Settings → Profile, dengan user yang bisa melihat semua project.',
        server: {
            example: 'https://dokploy.example.com',
            hint: 'Yang biasa dibuka di browser. Harus https, jadi pasang domainnya dulu kalau masih memakai IP dan port.',
            certificate: askForFingerprint(443),
        },
    },
    portainer: {
        label: 'Portainer',
        group: 'Panel aplikasi',
        aliases: ['Docker'],
        credentials: [secret('Access token')],
        permissions: 'Buat di My account → Access tokens, dengan user yang bisa membuka semua environment-nya.',
        server: {
            example: 'https://192.0.2.10:9443',
            hint: 'Yang biasa dibuka di browser, yang memakai https.',
            certificate: askForFingerprint(9443),
        },
    },
    kubernetes: {
        label: 'Kubernetes',
        group: 'Panel aplikasi',
        aliases: ['K8s', 'K3s'],
        credentials: [secret('Token service account')],
        command: {
            label: 'Perintah untuk Kubernetes',
            text: kubernetesCommand,
            hint: 'Jalankan sekali di tempat Anda biasa memakai kubectl. Tokennya muncul di baris terakhir, dan cuma bisa membaca.',
        },
        permissions: 'Tempel token dari hasil perintah tadi.',
        server: {
            example: 'https://192.0.2.10:6443',
            hint: 'Alamat API server, yang ada di bagian “server” di file kubeconfig.',
            certificate: askForFingerprint(6443),
        },
    },
};
