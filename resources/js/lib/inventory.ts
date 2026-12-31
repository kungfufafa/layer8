import type {
    ChangeAction,
    Coverage,
    EntityKey,
    EntityType,
    ExpiryBucket,
    Lifecycle,
    Listing,
    PathStatus,
    Severity,
    StepKind,
    StepNote,
    TunnelStatus,
} from '@/types/inventory';

export const lifecycles = {
    planned: { label: 'Direncanakan', color: 'sky' },
    active: { label: 'Aktif', color: 'green' },
    deprecated: { label: 'Akan dihentikan', color: 'orange' },
    decommissioned: { label: 'Sudah dihentikan', color: 'red' },
} as const satisfies Record<Lifecycle, unknown>;

export const lifecycleKeys = Object.keys(lifecycles) as Lifecycle[];

export const changeActions = {
    create: { label: 'Ditambah', color: 'green' },
    update: { label: 'Diubah', color: 'sky' },
    publish: { label: 'Diterapkan', color: 'blue' },
    delete: { label: 'Dihapus', color: 'red' },
    restore: { label: 'Dipulihkan', color: 'purple' },
    assign_project: { label: 'Project diatur', color: 'purple' },
    apply_template: { label: 'Template dipakai', color: 'purple' },
    revert: { label: 'Dibatalkan', color: 'orange' },
    verify: { label: 'Dicek', color: 'turquoise' },
    grant: { label: 'Diberikan', color: 'blue' },
    revoke: { label: 'Dicabut', color: 'red' },
    upload: { label: 'Diunggah', color: 'green' },
    copy: { label: 'Disalin', color: 'sky' },
} as const satisfies Record<ChangeAction, unknown>;

export const severities = {
    error: { label: 'Salah', color: 'red' },
    warning: { label: 'Perlu dicek', color: 'orange' },
    info: { label: 'Info', color: 'sky' },
} as const satisfies Record<Severity, unknown>;

export const pathStatuses = {
    complete: { label: 'Lengkap', color: 'green' },
    incomplete: { label: 'Belum lengkap', color: 'orange' },
    error: { label: 'Putus', color: 'red' },
    no_dns: { label: 'Belum ada DNS', color: 'gray' },
} as const satisfies Record<PathStatus, unknown>;

export const expiryBuckets = {
    expired: { label: 'Sudah habis', color: 'red' },
    week: { label: '7 hari lagi', color: 'red' },
    month: { label: '30 hari lagi', color: 'orange' },
    quarter: { label: '90 hari lagi', color: 'yellow' },
    later: { label: 'Masih lama', color: 'green' },
    unknown: { label: 'Belum diisi', color: 'gray' },
    not_applicable: { label: 'Tidak berlaku', color: 'gray' },
} as const satisfies Record<ExpiryBucket, unknown>;

export const coverages = {
    self_owned: { label: 'Milik sendiri', color: 'green' },
    covered: { label: 'Ada langganan', color: 'green' },
    inherited: { label: 'Ikut server induk', color: 'sky' },
    unknown: { label: 'Belum ada langganan', color: 'orange' },
} as const satisfies Record<Coverage, unknown>;

export const stepKinds: Record<StepKind, string> = {
    dns: 'DNS',
    ip: 'IP',
    hop: 'Hop',
    workload: 'Workload',
    server: 'Server',
    hosting: 'Hosting',
};

export const tunnelStatuses = {
    healthy: { label: 'Tersambung', color: 'green' },
    degraded: { label: 'Sebagian putus', color: 'orange' },
    down: { label: 'Mati', color: 'red' },
    inactive: { label: 'Belum pernah tersambung', color: 'gray' },
    unknown: { label: 'Tidak diketahui', color: 'gray' },
} as const satisfies Record<TunnelStatus, unknown>;

export const stepNotes: Record<StepNote, string> = {
    dns_unknown: 'DNS record-nya belum dicatat.',
    cname_outside_inventory: 'CNAME ini mengarah ke nama di luar inventaris.',
    cname_loop: 'CNAME-nya berputar balik.',
    ip_not_in_inventory: 'IP ini belum ada di inventaris.',
    ip_unclear: 'IP ini ada di beberapa network. Masukkan subdomain dan network-nya ke project klien yang sama.',
    no_listener: 'Belum ada listener di IP ini.',
    no_matching_rule: 'Belum ada aturan untuk host ini.',
    rule_without_target: 'Aturannya belum punya tujuan.',
    hop_loop: 'Trafiknya berputar balik ke hop yang sama.',
    route_unknown: 'Dicocokkan dari nama aplikasi. Rute ke sini belum dicatat.',
    server_unknown: 'Servernya belum dicatat.',
    tunnel_unknown: 'Tunnel ini tidak ada di akun Cloudflare yang terhubung.',
    tunnel_rules_unknown: 'Tujuannya diatur di server tunnel itu. Hubungkan servernya lewat SSH supaya terbaca.',
    tunnel_host_unknown:
        'Belum diketahui tunnel ini berjalan di server mana. Hubungkan servernya lewat SSH, atau isi “Berjalan di” pada tunnel-nya.',
    forward_target_unknown:
        'Router meneruskannya ke alamat lokal ini, tapi belum ada server dengan alamat itu. Hubungkan servernya lewat SSH, atau akun Proxmox-nya.',
};

export function splitTags(tags: string) {
    return tags
        .split(',')
        .map((tag) => tag.trim())
        .filter(Boolean);
}

/** What an item of another client is called, for someone who may not see it. */
export const hiddenLabel = 'Item klien lain';

export function keyOf({ entity_type, id }: EntityKey) {
    return `${entity_type}:${id}`;
}

/** Kinds that every client uses, so that they are in every scope. */
export const sharedTypes: EntityType[] = ['environment', 'team', 'person'];

/** Whether an item is in a client or project. What that takes is gathered once, so that each answer is quick. */
export function scopeTest(
    listings: Listing[],
    find: (key: EntityKey) => Listing | undefined,
    scope: Listing | undefined,
): (key: EntityKey) => boolean {
    if (!scope) {
        return () => true;
    }

    const client = scope.entity_type === 'client' ? scope.id : scope.client_id;
    const projects = new Set(
        scope.entity_type === 'project'
            ? [scope.id]
            : listings.filter((listing) => listing.client_id === scope.id).map((listing) => listing.id),
    );

    return (key) => {
        if (sharedTypes.includes(key.entity_type)) {
            return true;
        }

        if (key.entity_type === 'client') {
            return key.id === client;
        }

        return find(key)?.projects.some((project) => projects.has(project)) ?? false;
    };
}

const dateFormat = new Intl.DateTimeFormat('id', { dateStyle: 'medium', timeZone: 'UTC' });
const dateTimeFormat = new Intl.DateTimeFormat('id', { dateStyle: 'medium', timeStyle: 'short' });

export function formatDate(date: string) {
    return dateFormat.format(new Date(date));
}

export function formatDateTime(time: string) {
    return dateTimeFormat.format(new Date(time));
}

/** The short name of the reader's time zone, such as WIB, which every time on a page is in. */
export function zoneName() {
    const parts = new Intl.DateTimeFormat('id', { timeZoneName: 'short' }).formatToParts(new Date());

    return parts.find(({ type }) => type === 'timeZoneName')?.value ?? '';
}

export function formatMoney(amount: string, currency = 'IDR') {
    try {
        return new Intl.NumberFormat('id', {
            style: 'currency',
            currency,
            maximumFractionDigits: currency === 'IDR' ? 0 : undefined,
            trailingZeroDisplay: 'stripIfInteger',
        }).format(Number(amount));
    } catch {
        return `${currency} ${amount}`;
    }
}

/** Suggests a name, with a number when something else already has it. */
export function suggestName(label: string, others: { name: string }[]) {
    const isTaken = (name: string) => others.some((other) => other.name.toLowerCase() === name.toLowerCase());
    let name = label;

    for (let number = 2; isTaken(name); number++) {
        name = `${label} ${number}`;
    }

    return name;
}

const sizeUnits = ['KB', 'MB', 'GB', 'TB', 'PB'];

/** Writes a size in bytes the way that providers sell it. */
export function formatSize(bytes: number) {
    if (bytes < 1024) {
        return `${bytes} B`;
    }

    let size = bytes / 1024;
    let unit = 0;

    for (; size >= 1000 && unit < sizeUnits.length - 1; unit++) {
        size /= 1024;
    }

    return `${new Intl.NumberFormat('id', { maximumFractionDigits: size < 10 ? 1 : 0 }).format(size)} ${sizeUnits[unit]}`;
}

export function formatDaysLeft(days: number) {
    if (days === 0) {
        return 'Hari ini';
    }

    return days < 0 ? `Lewat ${-days} hari` : `${days} hari lagi`;
}
