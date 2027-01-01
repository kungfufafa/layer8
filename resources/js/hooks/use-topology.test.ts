import { expect, test } from 'vite-plus/test';

import { focusOfUrl } from '@/hooks/use-topology';

test('reads a subdomain or node from the map URL', () => {
    expect(focusOfUrl('/topology?subdomain=12')).toEqual({ subdomain: 12 });
    expect(focusOfUrl('/topology?node=dns:4&hidden[]=data')).toMatchObject({ node: { id: 'dns:4' } });
    expect(focusOfUrl('/topology')).toBeNull();
    expect(focusOfUrl('/topology?subdomain=abc')).toBeNull();
});

test('prefers the subdomain when both query values are present', () => {
    expect(focusOfUrl('/topology?subdomain=3&node=ip:9')).toEqual({ subdomain: 3 });
});
