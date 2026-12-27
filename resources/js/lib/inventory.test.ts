import { describe, expect, it } from 'vite-plus/test';

import { formatDaysLeft, formatMoney, formatSize, splitTags, suggestName } from '@/lib/inventory';

describe('splitTags', () => {
    it('drops spaces and empty tags', () => {
        expect(splitTags(' produksi, ,klien-a ,')).toEqual(['produksi', 'klien-a']);
    });
});

describe('suggestName', () => {
    it('keeps a name that nothing has', () => {
        expect(suggestName('Server', [{ name: 'Router' }])).toBe('Server');
    });

    it('counts on past names that are taken, whatever their letter case', () => {
        expect(suggestName('Server', [{ name: 'server' }, { name: 'Server 2' }, { name: 'Server 4' }])).toBe(
            'Server 3',
        );
    });
});

describe('formatSize', () => {
    it('writes sizes the way providers sell them', () => {
        expect(formatSize(1536)).toBe('1,5 KB');
        expect(formatSize(5 * 1024 ** 3)).toBe('5 GB');
        expect(formatSize(250 * 1024 ** 2)).toBe('250 MB');
    });

    it('moves to the next unit before a number reaches four digits', () => {
        expect(formatSize(1000 * 1024)).toBe('1 MB');
        expect(formatSize(2 * 1024 ** 6)).toBe('2.048 PB');
    });
});

describe('formatMoney', () => {
    it('writes rupiah without cents', () => {
        expect(formatMoney('150000.00')).toMatch(/^Rp\s150\.000$/);
    });

    it('keeps the cents of other currencies only when there are any', () => {
        expect(formatMoney('12.50', 'USD')).toMatch(/12,50/);
        expect(formatMoney('12.00', 'USD')).not.toMatch(/,/);
    });

    it('still shows a currency that it doesn’t know', () => {
        expect(formatMoney('10', 'not a currency')).toBe('not a currency 10');
    });
});

describe('formatDaysLeft', () => {
    it('tells today, the days left, and the days past', () => {
        expect(formatDaysLeft(0)).toBe('Hari ini');
        expect(formatDaysLeft(3)).toBe('3 hari lagi');
        expect(formatDaysLeft(-2)).toBe('Lewat 2 hari');
    });
});
