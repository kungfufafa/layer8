import type { AlertKind, Monitor, Period, WatchedMonitor } from '@/types/monitors';

/** After this long without a check, checking has stopped. */
const STALE_AFTER = 3 * 60_000;

export type MonitorState = 'down' | 'checking' | 'pending' | 'up' | 'paused';

/** What needs attention comes first. */
export const monitorStates = {
    down: { label: 'Mati', color: 'red' },
    checking: { label: 'Dicek ulang', color: 'orange' },
    pending: { label: 'Belum pernah nyala', color: 'gray' },
    up: { label: 'Nyala', color: 'green' },
    paused: { label: 'Dijeda', color: 'gray' },
} as const satisfies Record<MonitorState, unknown>;

export function stateOf({ is_paused, status, failing_since }: Monitor): MonitorState {
    if (is_paused) {
        return 'paused';
    }

    return status === 'up' && failing_since ? 'checking' : status;
}

const order = Object.keys(monitorStates);

export function sortMonitors(monitors: WatchedMonitor[]) {
    return monitors.toSorted(
        (a, b) => order.indexOf(stateOf(a)) - order.indexOf(stateOf(b)) || a.name.localeCompare(b.name),
    );
}

export function isStale(checkedAt: string | null, now: number) {
    return checkedAt !== null && now - Date.parse(checkedAt) > STALE_AFTER;
}

/** The share of checks that went well, or nothing without checks. */
export function uptimeOf(periods: (Period | null)[]) {
    const checks = periods.reduce((total, period) => total + (period?.checks ?? 0), 0);
    const failures = periods.reduce((total, period) => total + (period?.failures ?? 0), 0);

    return checks > 0 ? (checks - failures) / checks : null;
}

const percentFormat = new Intl.NumberFormat('id', { style: 'percent', maximumFractionDigits: 2 });

/** Rounds down, so that it only says 100% when nothing went wrong. */
export function formatUptime(uptime: number | null) {
    return uptime === null ? '-' : percentFormat.format(Math.floor(uptime * 10_000) / 10_000);
}

const numberFormat = new Intl.NumberFormat('id');

export const formatResponse = (milliseconds: number) => `${numberFormat.format(milliseconds)} ms`;

/** Writes a duration with its two largest units, such as "2 jam 5 menit". */
export function formatDuration(milliseconds: number) {
    const minutes = Math.max(0, Math.floor(milliseconds / 60_000));
    const parts = [
        [Math.floor(minutes / 1440), 'hari'],
        [Math.floor(minutes / 60) % 24, 'jam'],
        [minutes % 60, 'menit'],
    ]
        .filter(([count]) => count)
        .slice(0, 2)
        .map(([count, unit]) => `${count} ${unit}`);

    return parts.join(' ') || 'kurang dari semenit';
}

export const daysUntil = (time: string, now: number) => Math.floor((Date.parse(time) - now) / 86_400_000);

/** What is checked, in words if it isn't an address that can be opened. */
export function subjectOf({ address, entity, name }: WatchedMonitor) {
    if (address) {
        return address;
    }

    switch (entity?.entity_type) {
        case 'compute_node':
            return 'Port SSH servernya';
        case 'data_store':
            return 'Koneksi databasenya, lewat SSH';
        default:
            return `https://${name}`;
    }
}

export const alertKinds: Record<AlertKind, { label: string; initial: string }> = {
    down: { label: 'Mati', initial: '🔴 <b>{nama}</b> mati\n{alasan}\n\n{daftar}\n\nSejak {jam}' },
    up: { label: 'Nyala lagi', initial: '🟢 <b>{nama}</b> nyala lagi\nMati selama {lama}, sejak {jam}\n\n{daftar}' },
    certificate: { label: 'SSL hampir habis', initial: '🟡 SSL <b>{nama}</b> hampir habis\n{alasan}\n\n{daftar}' },
};

interface Variable {
    name: string;
    label: string;
    /** The kinds of messages where it means something. */
    kinds?: AlertKind[];
}

const variables: Variable[] = [
    { name: 'nama', label: 'Apa yang mati atau nyala' },
    { name: 'alasan', label: 'Kenapa', kinds: ['down', 'certificate'] },
    { name: 'daftar', label: 'Semua yang kena, kalau lebih dari satu' },
    { name: 'server', label: 'Servernya' },
    { name: 'jam', label: 'Sejak kapan matinya', kinds: ['down', 'up'] },
    { name: 'lama', label: 'Berapa lama matinya', kinds: ['up'] },
    { name: 'link', label: 'Link ke halaman ini' },
];

export const variablesOf = (kind: AlertKind) => variables.filter(({ kinds }) => !kinds || kinds.includes(kind));

/** Fills in a message the way the server does, with a server that has two sites on it as the example. */
export function exampleOf(kind: AlertKind, message: string) {
    const isCertificate = kind === 'certificate';
    const values: Record<string, string> = {
        nama: isCertificate ? 'app.example.com' : 'server-1 dan semua isinya (2)',
        alasan: isCertificate ? 'Habis 31/12/2026 07.00, 7 hari lagi.' : 'Terlalu lama tidak menjawab.',
        daftar: isCertificate ? '' : '• app.example.com\n• www.example.com',
        server: 'server-1',
        jam: isCertificate ? '' : '24/12/2026 14.02',
        lama: kind === 'up' ? '12 menit' : '',
        link: `${window.location.origin}/monitors`,
    };

    return message
        .trim()
        .replace(/\{([a-z]+)\}/g, (variable, name: string) => values[name] ?? variable)
        .replace(/\n[ \t]*\n(?:[ \t]*\n)+/g, '\n\n');
}
