import { afterEach, describe, expect, it } from 'vite-plus/test';

import { localValue, momentOf, stateOf } from '@/lib/maintenance';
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
    const window = { starts_at: '2026-12-24T15:00:00Z', ends_at: '2026-12-24T21:00:00Z' } as MaintenanceWindow;

    it('is open from its start until just before its end', () => {
        expect(stateOf(window, Date.parse('2026-12-24T14:59:59Z'))).toBe('planned');
        expect(stateOf(window, Date.parse('2026-12-24T15:00:00Z'))).toBe('open');
        expect(stateOf(window, Date.parse('2026-12-24T21:00:00Z'))).toBe('over');
    });
});
