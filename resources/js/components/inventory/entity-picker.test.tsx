import { cleanup, render } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vite-plus/test';

import { PickerPopover } from '@/components/inventory/entity-picker';

const mock = vi.hoisted(() => ({
    directory: [] as Array<{
        entity_type: string;
        id: number;
        label: string;
        lifecycle: string;
        projects: number[];
        client_id: number | null;
    }>,
}));

vi.mock('@inertiajs/react', async (importOriginal) => ({
    ...(await importOriginal()),
    usePage: () => ({
        url: '/domains',
        props: { user: { role: 'admin', sees_every_client: true }, directory: mock.directory },
    }),
    router: { post: vi.fn(), on: () => () => {} },
}));

afterEach(() => {
    cleanup();
    mock.directory = [];
});

it('does not read the directory while the picker is closed', () => {
    const seen = new Set<number>();
    mock.directory = Array.from({ length: 200 }, (_, n) => ({
        entity_type: 'project',
        id: n + 1,
        label: `Client project ${n}`,
        get lifecycle() {
            seen.add(n);
            return 'active';
        },
        projects: [],
        client_id: null,
    }));

    render(
        <PickerPopover types={['project']} selected={[]} trigger={<button type="button" />} onPick={() => {}}>
            Choose
        </PickerPopover>,
    );

    expect(seen.size).toBe(0);
});
