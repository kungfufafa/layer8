import { describe, expect, it } from 'vite-plus/test';

import { describeInterruption, hasStopped } from '@/lib/interruptions';
import type { Interruption } from '@/types/interruptions';

const scheduler: Interruption = { kind: 'process', process: 'scheduler', since: null };
const account: Interruption = { kind: 'account', id: 1, name: 'Cloudflare', failure: 'unauthorized', since: null };

describe('describeInterruption', () => {
    it('says which process stopped and what waits for it', () => {
        expect(describeInterruption(scheduler)).toEqual({
            title: 'Penjadwal Layer8 tidak jalan',
            hint: 'Sinkronisasi, pemantauan, dan backup berhenti sampai schedule:work dijalankan lagi.',
        });
    });

    it('says why an account can’t be read, in the words for accounts', () => {
        expect(describeInterruption(account)).toEqual({
            title: 'Cloudflare: tidak bisa dibaca',
            hint: 'Tokennya ditolak. Ganti tokennya, atau periksa izinnya.',
        });
        expect(describeInterruption({ ...account, kind: 'server' }).hint).toMatch(/^Server menolak kunci Layer8/);
    });

    it('points at the log when it doesn’t know why', () => {
        expect(describeInterruption({ ...account, failure: null }).hint).toBe(
            'Sinkronisasinya tidak jalan. Rinciannya ada di log aplikasi.',
        );
    });
});

describe('hasStopped', () => {
    it('only counts the processes that are needed', () => {
        expect(hasStopped([scheduler, account], 'worker')).toBe(false);
        expect(hasStopped([scheduler, account], 'worker', 'scheduler')).toBe(true);
        expect(hasStopped([account], 'scheduler')).toBe(false);
    });
});
