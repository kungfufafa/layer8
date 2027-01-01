import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vite-plus/test';

import { SearchPanel } from '@/components/search-panel';

const mock = vi.hoisted(() => ({
    role: 'admin' as 'admin' | 'editor' | 'viewer',
    closed: [] as string[],
    directory: [] as Array<{
        entity_type: string;
        id: number;
        label: string;
        lifecycle: string | null;
        projects: number[];
        client_id: number | null;
        tags?: string;
    }>,
    visit: vi.fn(),
}));

vi.mock('@inertiajs/react', async (importOriginal) => ({
    ...(await importOriginal()),
    usePage: () => ({
        url: '/backup-destinations',
        props: {
            user: { role: mock.role, sees_every_client: true, closed: mock.closed },
            directory: mock.directory,
        },
    }),
    router: { visit: mock.visit },
}));

vi.mock('next-themes', () => ({
    useTheme: () => ({ setTheme: vi.fn() }),
}));

class ResizeObserver {
    observe() {}
    unobserve() {}
    disconnect() {}
}

vi.stubGlobal('ResizeObserver', ResizeObserver);
Element.prototype.scrollIntoView = () => {};

afterEach(() => {
    cleanup();
    mock.role = 'admin';
    mock.closed = [];
    mock.directory = [];
    mock.visit.mockReset();
});

const listing = (id: number, label: string, extra: { entity_type?: string; tags?: string } = {}) => ({
    entity_type: extra.entity_type ?? 'ip',
    id,
    label,
    lifecycle: 'active',
    projects: [],
    client_id: null,
    tags: extra.tags ?? '',
});

it('finds inventory by tag, IP, and key', () => {
    mock.directory = [
        listing(1, '198.51.100.10', { tags: 'prod, pci' }),
        listing(2, 'db.example', { entity_type: 'subdomain', tags: 'db' }),
    ];

    render(<SearchPanel onClose={() => {}} />);

    fireEvent.change(screen.getByPlaceholderText('Domain, IP, server, project, tag...'), { target: { value: 'pci' } });
    expect(screen.getByText('198.51.100.10')).toBeTruthy();
    expect(screen.queryByText('db.example')).toBeNull();

    fireEvent.change(screen.getByPlaceholderText('Domain, IP, server, project, tag...'), {
        target: { value: '198.51.100.10' },
    });
    expect(screen.getByText('198.51.100.10')).toBeTruthy();

    fireEvent.change(screen.getByPlaceholderText('Domain, IP, server, project, tag...'), {
        target: { value: 'subdomain:2' },
    });
    expect(screen.getByText('db.example')).toBeTruthy();
});

it('shows Tambah jalur when the person may change the inventory', () => {
    render(<SearchPanel onClose={() => {}} />);

    expect(screen.getByText('Tambah jalur')).toBeTruthy();
});

it('offers a viewer no Tambah jalur or other add and connect actions', () => {
    mock.role = 'viewer';

    render(<SearchPanel onClose={() => {}} />);

    expect(screen.queryByText('Tambah jalur')).toBeNull();
    expect(screen.queryByText('Tambah penyimpanan')).toBeNull();
    expect(screen.queryByText('Hubungkan akun')).toBeNull();
    expect(screen.queryByText('Tambah dan hubungkan')).toBeNull();
});

it('hides Tambah jalur and forbidden connect actions for a scoped editor', () => {
    mock.role = 'editor';
    mock.closed = ['/syncs', '/evaluations', '/paths'];

    render(<SearchPanel onClose={() => {}} />);

    expect(screen.queryByText('Tambah jalur')).toBeNull();
    expect(screen.queryByText('Hubungkan akun')).toBeNull();
    expect(screen.queryByText('Hubungkan server lewat SSH')).toBeNull();
    expect(screen.queryByText('Hubungkan AI')).toBeNull();
    expect(screen.getByText('Tambah Domain')).toBeTruthy();
});
