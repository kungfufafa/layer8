import { describe, expect, it } from 'vite-plus/test';

import { formatDateTime } from '@/lib/inventory';
import { describeFailure, isFailing } from '@/lib/monitors';
import type { Channel } from '@/types/monitors';

const failing = {
    failure: 'Alamatnya menjawab dengan status 503.',
    failed_at: '2026-12-24T05:21:00Z',
    failing_since: '2026-12-24T03:00:00Z',
    retry_at: '2026-12-24T06:21:00Z',
    is_waiting: true,
    is_paused: false,
} as Channel;

describe('describeFailure', () => {
    it('says since when a channel fails, not when it last failed, and when it is tried again', () => {
        const retry = new Intl.DateTimeFormat('id', { timeStyle: 'short' }).format(new Date(failing.retry_at!));

        expect(describeFailure(failing)).toBe(
            `Gagal sejak ${formatDateTime('2026-12-24T03:00:00Z')}, dicoba lagi pukul ${retry}. ${failing.failure}`,
        );
    });

    it('leaves out the next try when nothing waits', () => {
        expect(describeFailure({ ...failing, retry_at: null })).toBe(
            `Gagal sejak ${formatDateTime('2026-12-24T03:00:00Z')}. ${failing.failure}`,
        );
    });

    it('falls back on the last failure for a channel that failed before it was counted', () => {
        expect(describeFailure({ ...failing, failing_since: null, retry_at: null })).toBe(
            `Gagal sejak ${formatDateTime('2026-12-24T05:21:00Z')}. ${failing.failure}`,
        );
    });

    it('tells the last failure as past once nothing waits, also for a paused channel', () => {
        const past = `Terakhir gagal ${formatDateTime('2026-12-24T05:21:00Z')}. ${failing.failure}`;

        for (const channel of [
            { ...failing, is_waiting: false },
            { ...failing, is_paused: true },
        ]) {
            expect(isFailing(channel)).toBe(false);
            expect(describeFailure(channel)).toBe(past);
        }
        expect(isFailing(failing)).toBe(true);
    });
});
