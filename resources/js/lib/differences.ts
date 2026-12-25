import { router } from '@inertiajs/react';
import { toast } from 'sonner';

import { billingCycles, entities } from '@/lib/entities';
import { formatDate, formatMoney } from '@/lib/inventory';
import type { Difference, DifferenceKind, EdgePart, EntityType, SyncFailure, Value } from '@/types/inventory';

/** What Cloudflare calls the permission to read each part, in the list where it's chosen. */
export const edgePermissions: Record<EdgePart, { scope: 'Account' | 'Zone'; name: string; reveals: string }> = {
    tunnels: { scope: 'Account', name: 'Cloudflare Tunnel', reveals: 'tunnel' },
    workers: { scope: 'Account', name: 'Workers Scripts', reveals: 'Worker' },
    routes: { scope: 'Zone', name: 'Workers Routes', reveals: 'alamat Worker' },
    pages: { scope: 'Account', name: 'Cloudflare Pages', reveals: 'Pages' },
    buckets: { scope: 'Account', name: 'Workers R2 Storage', reveals: 'R2' },
    databases: { scope: 'Account', name: 'D1', reveals: 'D1' },
    namespaces: { scope: 'Account', name: 'Workers KV Storage', reveals: 'KV' },
};

const inWords = new Intl.ListFormat('id');

/** What isn't known, without the addresses of Workers when the Workers themselves aren't known either. */
export const listUnread = (parts: EdgePart[]) =>
    inWords.format(
        parts
            .filter((part) => part !== 'routes' || !parts.includes('workers'))
            .map((part) => edgePermissions[part].reveals),
    );

export const syncFailures: Record<SyncFailure, string> = {
    unauthorized: 'Tokennya ditolak. Ganti tokennya, atau periksa izinnya.',
    unreachable: 'Tidak bisa dihubungi. Nanti dicoba lagi otomatis.',
    untrusted: 'Sertifikatnya bukan yang dulu dicocokkan. Periksa dulu sebelum dilanjutkan.',
    unexpected: 'Jawabannya tidak bisa dibaca. Rinciannya ada di log aplikasi.',
};

export const connectionFailures: Record<SyncFailure, string> = {
    unauthorized: 'Server menolak kunci Layer8. Jalankan lagi perintahnya di server, lalu hubungkan ulang.',
    unreachable: 'Server tidak menjawab. Nanti dicoba lagi otomatis.',
    untrusted: 'Kunci servernya berbeda dari sebelumnya. Kalau memang baru dipasang ulang, hubungkan lagi.',
    unexpected: 'Jawabannya tidak bisa dibaca. Rinciannya ada di log aplikasi.',
};

export const differenceKinds = {
    missing: { label: 'Belum dicatat', color: 'green' },
    changed: { label: 'Berbeda', color: 'orange' },
    gone: { label: 'Hanya di Layer8', color: 'red' },
} as const satisfies Record<DifferenceKind, unknown>;

/** What can be recorded about every kind of item. */
const commonFields: Record<string, string> = {
    lifecycle: 'Status',
    notes: 'Catatan',
    tags: 'Tag',
    service: 'Tujuan',
    tunnel_id: 'ID tunnel',
};

export function labelOfField(type: EntityType, field: string) {
    const { fields, links, gaps } = entities[type];
    const found =
        fields.find(({ name }) => name === field || name.endsWith(`.${field}`)) ??
        links.find(({ rel }) => rel === field);

    return found?.label ?? gaps?.[field] ?? commonFields[field] ?? field;
}

export function describeValue(field: string, value: Value) {
    if (value === null) {
        return 'belum diisi';
    }

    if (typeof value === 'boolean') {
        return value ? 'Ya' : 'Tidak';
    }

    switch (field) {
        case 'expires_on':
            return formatDate(String(value));
        case 'price': {
            const [currency, amount] = String(value).split(' ');

            return formatMoney(amount, currency);
        }
        case 'billing_cycle':
            return typeof value === 'number' ? `${value} bulan` : (billingCycles[value] ?? value);
        default:
            return String(value);
    }
}

/** What is recorded, and what the provider says instead. */
export function sidesOf({ kind, entity_type, field, recorded, observed }: Difference): [string, string] {
    if (field) {
        return [describeValue(field, recorded), describeValue(field, observed)];
    }

    const present = (value: Value) => (value === null || entity_type === 'subscription' ? 'ada' : String(value));

    return kind === 'missing' ? ['tidak ada', present(observed)] : [present(recorded), 'tidak ada'];
}

export function actionOf({ kind, entity_type }: Pick<Difference, 'kind' | 'entity_type'>) {
    switch (kind) {
        case 'missing':
            return 'Tambahkan';
        case 'changed':
            return 'Pakai yang ini';
        case 'gone':
            return entity_type === 'dns_record' ? 'Hapus di Layer8' : 'Tandai dihentikan';
    }
}

/** What the provider would do to match the inventory, for the differences where that is possible. */
export function reverseActionOf({ kind, entity_type, field, recorded }: Difference) {
    if (entity_type !== 'dns_record' || kind === 'missing') {
        return undefined;
    }

    if (kind === 'gone') {
        return 'Buat';
    }

    return field === 'target' || (field === 'proxied' && recorded !== null) ? 'Ubah' : undefined;
}

function send(url: string, keys: string[], onSuccess?: () => void) {
    router.post(
        url,
        { keys },
        {
            preserveScroll: true,
            onSuccess,
            onError: (errors) => toast.error(Object.values(errors).join(' ')),
        },
    );
}

export const applyDifferences = (keys: string[], onSuccess?: () => void) =>
    send('/applied-differences', keys, onSuccess);

export const ignoreDifferences = (keys: string[], onSuccess?: () => void) =>
    send('/ignored-differences', keys, onSuccess);
