import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vite-plus/test';

import Index from '@/pages/MaintenanceWindows/Index';

const mock = vi.hoisted(() => ({ url: '', replace: vi.fn() }));

vi.mock('@inertiajs/react', async (original) => ({
    ...(await original<typeof import('@inertiajs/react')>()),
    usePage: () => ({ url: mock.url, props: { user: { role: 'editor', closed: [] } } }),
    router: { replace: mock.replace, delete: vi.fn() },
}));
vi.mock('@/components/page', () => ({
    Page: ({ actions, children }: { actions: React.ReactNode; children: React.ReactNode }) => (
        <>
            {actions}
            {children}
        </>
    ),
    Sections: ({ children }: { children: React.ReactNode }) => children,
    Section: ({ children }: { children: React.ReactNode }) => children,
}));

const targets = { client: [], project: [{ id: 3, label: 'Toko Online' }], compute_node: [] };
const noTargets = { client: [], project: [], compute_node: [] };

const renderPage = (url: string, mayMute = targets) => {
    mock.url = url;
    render(<Index windows={[]} targets={mayMute} can_mute_everything={false} longest_days={30} />);
};
const target = () => screen.getByLabelText('Untuk').textContent;
const reason = () => screen.getByLabelText<HTMLTextAreaElement>('Alasan').value;

afterEach(() => {
    cleanup();
    vi.clearAllMocks();
});

it('opens the form that a link fills in, and takes the link out of the address', () => {
    renderPage('/maintenance-windows?add&target=project:3&reason=Ganti+disk&back=/monitors');

    expect(target()).toContain('Project · Toko Online');
    expect(reason()).toBe('Ganti disk');
    expect(mock.replace).toHaveBeenCalledWith({
        url: '/maintenance-windows',
        preserveState: true,
        preserveScroll: true,
    });
});

it('leaves the target open when the person may not mute it', () => {
    renderPage('/maintenance-windows?add&target=project:8&reason=Ganti+disk');

    expect(target()).toMatch(/^Pilih/);
    expect(reason()).toBe('Ganti disk');
});

it('starts empty again after the filled in form was closed', () => {
    renderPage('/maintenance-windows?add&target=project:3&reason=Ganti+disk');
    fireEvent.click(screen.getByRole('button', { name: 'Batal' }));
    expect(screen.queryByLabelText('Alasan')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'Tambah' }));
    expect(target()).toMatch(/^Pilih/);
    expect(reason()).toBe('');
});

it('opens nothing for someone who may not mute anything', () => {
    renderPage('/maintenance-windows?add&target=project:3', noTargets);

    expect(screen.queryByLabelText('Alasan')).toBeNull();
    expect(mock.replace).not.toHaveBeenCalled();
});
