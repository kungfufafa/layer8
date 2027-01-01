import { afterEach, describe, expect, it } from 'vite-plus/test';

import { localValue, momentOf, reachNote, stateOf, targetLabel, windowHref, windowTargetOf } from '@/lib/maintenance';
import { backLinkOf, queryOf } from '@/lib/navigation';
import type { Listing } from '@/types/inventory';
import type { MaintenanceWindow } from '@/types/maintenance';

const zone = process.env.TZ;

afterEach(() => {
    process.env.TZ = zone;
});

describe('momentOf', () => {
    it('reads a time in the time zone of the reader', () => {
        process.env.TZ = 'Asia/Jakarta';

        expect(momentOf('2026-12-24T22:00')).toEqual({ at: new Date('2026-12-24T15:00:00Z'), isMoved: false });
    });

    it('says when an hour that the clocks skip was moved on', () => {
        process.env.TZ = 'Europe/Berlin';

        const moment = momentOf('2027-03-28T02:30');
        expect(moment?.isMoved).toBe(true);
        expect(localValue(moment!.at)).toBe('2027-03-28T03:30');
    });

    it('takes an hour that happens twice as it comes first', () => {
        process.env.TZ = 'Europe/Berlin';

        expect(momentOf('2027-10-31T02:30')).toEqual({ at: new Date('2027-10-31T00:30:00Z'), isMoved: false });
    });

    it('takes nothing for an empty field', () => {
        expect(momentOf('')).toBeNull();
    });
});

describe('stateOf', () => {
    const window = {
        starts_at: '2026-12-24T15:00:00Z',
        ends_at: '2026-12-24T21:00:00Z',
        state: 'planned',
    } as MaintenanceWindow;

    it('is open from its start until just before its end', () => {
        expect(stateOf(window, Date.parse('2026-12-24T14:59:59Z'))).toBe('planned');
        expect(stateOf(window, Date.parse('2026-12-24T15:00:00Z'))).toBe('open');
        expect(stateOf(window, Date.parse('2026-12-24T21:00:00Z'))).toBe('over');
    });

    it('is never behind what the server answered, also when the clock of the reader is', () => {
        const ended = { ...window, ends_at: '2026-12-24T16:00:00Z', state: 'over' } as MaintenanceWindow;

        expect(stateOf(ended, Date.parse('2026-12-24T15:59:00Z'))).toBe('over');
        expect(stateOf({ ...window, state: 'open' }, Date.parse('2026-12-24T14:59:00Z'))).toBe('open');
    });
});

describe('targetLabel', () => {
    it('names only the kind of what the reader does not see', () => {
        const window = { target: { entity_type: 'compute_node', id: null, label: null } } as MaintenanceWindow;

        expect(targetLabel(window)).toBe('Server yang dipakai bersama');
        expect(targetLabel({ ...window, target: null })).toBe('Semua');
    });
});

describe('reachNote', () => {
    const window = { author: 'Rina', reach: 'whole' } as MaintenanceWindow;

    it('says what a window leaves out because whoever answers for it may not change it', () => {
        expect(reachNote(window)).toBeNull();
        expect(reachNote({ ...window, reach: 'part' })).toBe(
            'Yang tidak boleh diubah Rina, seperti milik klien lain di server yang sama, tetap dikabari.',
        );
        expect(reachNote({ ...window, reach: 'nothing', author: null })).toBe(
            'Tidak membisukan apa pun, karena pembuatnya sudah tidak ada.',
        );
    });
});

describe('windowTargetOf', () => {
    const inProjects =
        (...projects: number[]) =>
        () =>
            ({ projects }) as Listing;

    it('is the item itself for a client, project, or server', () => {
        expect(windowTargetOf({ entity_type: 'client', id: 1 }, inProjects(3))).toBe('client:1');
        expect(windowTargetOf({ entity_type: 'project', id: 3 }, inProjects(3))).toBe('project:3');
        expect(windowTargetOf({ entity_type: 'compute_node', id: 5 }, inProjects(3))).toBe('compute_node:5');
    });

    it('is the project of anything else, unless that leaves a choice', () => {
        const subdomain = { entity_type: 'subdomain', id: 4 } as const;

        expect(windowTargetOf(subdomain, inProjects(3))).toBe('project:3');
        expect(windowTargetOf(subdomain, inProjects(3, 8))).toBeUndefined();
        expect(windowTargetOf(subdomain, inProjects())).toBeUndefined();
        expect(windowTargetOf(subdomain, () => undefined)).toBeUndefined();
        expect(windowTargetOf(null, inProjects(3))).toBeUndefined();
    });
});

describe('windowHref', () => {
    it('opens the form with what is filled in, and leads back to the same list', () => {
        const href = windowHref({
            target: 'project:3',
            reason: 'Menangani a & b: mati',
            back: '/problems?kind=not_answering&urgent=1',
        });
        const query = queryOf(href);

        expect(href.startsWith('/maintenance-windows?add&')).toBe(true);
        expect(query.get('target')).toBe('project:3');
        expect(query.get('reason')).toBe('Menangani a & b: mati');
        expect(backLinkOf(href)).toMatchObject({ label: 'Masalah', href: '/problems?kind=not_answering&urgent=1' });
    });

    it('leaves the target open when it is not known', () => {
        expect(queryOf(windowHref({ reason: 'Ganti disk', back: '/monitors' })).has('target')).toBe(false);
    });

    it('keeps the reason as short as the server wants it, without cutting an emoji in half', () => {
        const reason = queryOf(windowHref({ reason: '🔴'.repeat(600), back: '/monitors' })).get('reason');

        expect(reason).toBe('🔴'.repeat(500));
    });
});
