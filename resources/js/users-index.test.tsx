import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vite-plus/test';

import Index from '@/pages/Users/Index';

vi.mock('@/components/page', () => ({
    Page: ({ children }: React.PropsWithChildren) => children,
    Sections: ({ children }: React.PropsWithChildren) => children,
    Section: ({ children }: React.PropsWithChildren) => children,
}));

afterEach(cleanup);

it.each([
    ['viewer', 'Lihat'],
    ['editor', 'Lihat dan tulis'],
] as const)('shows effective storage access for role %s with a saved write grant', async (role, label) => {
    const user = {
        id: 2,
        name: 'Mira',
        email: 'mira@example.test',
        role,
        is_me: false,
        has_two_factor: false,
        sees_all_clients: true,
        client_ids: [],
        project_ids: [],
        storages: [{ id: 7, ability: 'manage' as const }],
    };
    const storages = [
        { id: 7, name: 'Kantor' },
        { id: 8, name: 'Arsip' },
    ];
    render(<Index users={[user]} clients={[]} storages={storages} />);

    fireEvent.click(screen.getByRole('button', { name: 'Atur Mira' }));
    fireEvent.click(await screen.findByRole('menuitem', { name: 'Atur akses' }));

    const kantor = await screen.findByRole('combobox', { name: 'Akses ke Kantor' });
    expect(within(kantor).getByText(label)).toBeTruthy();
    expect(screen.getByRole('combobox', { name: 'Akses ke Arsip' }).textContent).toContain('Tidak boleh');
    expect(user.storages[0].ability).toBe('manage');
});
