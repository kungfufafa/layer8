import { afterEach, describe, expect, it } from 'vite-plus/test';

import { localValue, momentOf, reachNote, stateOf, targetLabel } from '@/lib/maintenance';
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
