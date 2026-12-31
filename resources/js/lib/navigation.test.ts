import { expect, test } from 'vite-plus/test';

import { backLinkOf } from '@/lib/navigation';

const backTo = (back: string) => backLinkOf(`/domains?item=1&back=${encodeURIComponent(back)}`);

test('a link leads back to the page as it was narrowed down', () => {
    expect(backTo('/')).toMatchObject({ label: 'Beranda', href: '/' });
    expect(backTo('/problems?section=domains&urgent=1')).toMatchObject({
        label: 'Masalah',
        href: '/problems?section=domains&urgent=1',
    });
});

test('a link never leads back to anything but a page of the menu', () => {
    for (const elsewhere of ['', 'https://example.com', '//example.com/problems', 'javascript:alert(1)', '/logout']) {
        expect(backTo(elsewhere)).toBeUndefined();
    }

    expect(backLinkOf('/domains?item=1')).toBeUndefined();
});
