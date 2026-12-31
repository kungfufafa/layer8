import { expect, test } from 'vite-plus/test';

import { entities } from '@/lib/entities';
import { initialsOf, sectionKeys, sections, tintOf } from '@/lib/sections';
import type { EntityType } from '@/types/inventory';

test('every kind of item is in exactly one section', () => {
    const placed = sectionKeys.flatMap((key) => sections[key].types);

    expect([...placed].sort()).toEqual((Object.keys(entities) as EntityType[]).sort());
});

test('a name gets one or two letters, whatever it is written with', () => {
    expect(initialsOf('Klien Contoh')).toBe('KC');
    expect(initialsOf('A&B Contoh')).toBe('AB');
    expect(initialsOf('123 Toko')).toBe('1T');
    expect(initialsOf('é')).toBe('É');
    expect(initialsOf('e\u0301clair')).toBe('É');
    expect(initialsOf('  ')).toBe('?');
});

test('the same name always gets the same tint, and never the tint of a problem', () => {
    expect(tintOf('Klien Contoh')).toBe(tintOf('Klien Contoh'));

    for (const name of ['Klien Contoh', 'A&B Contoh', '123 Toko', 'é', 'Contoh Lain']) {
        expect(tintOf(name).tile).not.toMatch(/red|orange|yellow|green/);
    }
});
