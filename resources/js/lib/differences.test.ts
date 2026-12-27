import { describe, expect, it } from 'vite-plus/test';

import { actionOf, describeValue, reverseActionOf, sidesOf } from '@/lib/differences';
import type { Difference } from '@/types/inventory';

const difference = (changes: Partial<Difference>): Difference => ({
    key: 'k',
    source: 'Cloudflare',
    kind: 'changed',
    entity_type: 'dns_record',
    entity: { entity_type: 'dns_record', id: 1 },
    label: 'www',
    field: 'target',
    recorded: '203.0.113.1',
    observed: '203.0.113.2',
    ignored_id: null,
    ...changes,
});

describe('describeValue', () => {
    it('says what an empty or a yes-or-no value means', () => {
        expect(describeValue('notes', null)).toBe('belum diisi');
        expect(describeValue('proxied', true)).toBe('Ya');
        expect(describeValue('proxied', false)).toBe('Tidak');
    });

    it('writes a price in its own currency, and a cycle in months', () => {
        expect(describeValue('price', 'IDR 150000')).toMatch(/^Rp\s150\.000$/);
        expect(describeValue('billing_cycle', 3)).toBe('3 bulan');
    });
});

describe('sidesOf', () => {
    it('puts what is recorded beside what the provider says', () => {
        expect(sidesOf(difference({}))).toEqual(['203.0.113.1', '203.0.113.2']);
    });

    it('tells which side lacks an item', () => {
        const whole = { field: null, recorded: null, observed: null };

        expect(sidesOf(difference({ ...whole, kind: 'missing', observed: 'www' }))).toEqual(['tidak ada', 'www']);
        expect(sidesOf(difference({ ...whole, kind: 'gone', recorded: 'www' }))).toEqual(['www', 'tidak ada']);
    });
});

describe('actionOf', () => {
    it('removes a DNS record that is gone, but only marks anything else as stopped', () => {
        expect(actionOf({ kind: 'gone', entity_type: 'dns_record' })).toBe('Hapus di Layer8');
        expect(actionOf({ kind: 'gone', entity_type: 'domain' })).toBe('Tandai dihentikan');
    });
});

describe('reverseActionOf', () => {
    it('offers to change only what the provider can be told', () => {
        expect(reverseActionOf(difference({}))).toBe('Ubah');
        expect(reverseActionOf(difference({ kind: 'gone', field: null }))).toBe('Buat');
        expect(reverseActionOf(difference({ field: 'proxied', recorded: true }))).toBe('Ubah');
        expect(reverseActionOf(difference({ field: 'proxied', recorded: null }))).toBeUndefined();
        expect(reverseActionOf(difference({ field: 'ttl' }))).toBeUndefined();
        expect(reverseActionOf(difference({ kind: 'missing', field: null }))).toBeUndefined();
        expect(reverseActionOf(difference({ entity_type: 'domain' }))).toBeUndefined();
    });
});
