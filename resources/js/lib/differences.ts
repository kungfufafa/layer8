import { router } from '@inertiajs/react';
import { toast } from 'sonner';

import { billingCycles, entities } from '@/lib/entities';
import { formatDate, formatMoney } from '@/lib/inventory';
import type { Difference, DifferenceKind, EntityType, Source, SyncFailure, Value } from '@/types/inventory';

export const sources: Record<Source, { label: string; tokenUrl?: string; permissions: string }> = {
    hostinger: {
        label: 'Hostinger',
        tokenUrl: 'https://hpanel.hostinger.com/profile/api',
        permissions: 'Satu token berlaku untuk seluruh isi akun Hostinger itu.',
    },
    cloudflare: {
        label: 'Cloudflare',
        tokenUrl: 'https://dash.cloudflare.com/profile/api-tokens',
        permissions: 'Izin yang dibutuhkan: Zone Read dan DNS Edit. Kalau cuma mau membaca, cukup DNS Read.',
    },
    cpanel: {
        label: 'cPanel',
        permissions: 'Di cPanel, buka Manage API Tokens, lalu Create. Tokennya cuma muncul sekali.',
    },
    proxmox: {
        label: 'Proxmox',
        permissions: 'Cukup izin baca. Tempel “full-tokenid” dan “value” dari hasil perintah tadi.',
    },
};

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
const commonFields: Record<string, string> = { lifecycle: 'Status', notes: 'Catatan', tags: 'Tag' };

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
