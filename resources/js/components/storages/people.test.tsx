import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vite-plus/test';

import { People, type Person } from '@/components/storages/people';
import type { Storage } from '@/types/storages';

interface Answer {
    onSuccess?: () => void;
    onError?: (errors: Record<string, string>) => void;
}

const put = vi.hoisted(() => vi.fn((_url: string, _data: unknown, _answer?: Answer) => {}));

vi.mock('@inertiajs/react', async (original) => ({
    ...(await original<typeof import('@inertiajs/react')>()),
    router: { put },
}));

afterEach(() => {
    cleanup();
    vi.clearAllMocks();
});

const kantor: Storage = {
    id: 7,
    name: 'Kantor',
    kind: 'sftp',
    access: 'all_files',
    settings: { host: 'files.example.test' },
    folder: '',
    checked_at: '2026-12-27T02:00:00Z',
    failure: null,
    failing_since: null,
    used_bytes: null,
    free_bytes: null,
    total_bytes: null,
    usage_read_at: null,
    encryption_key_id: null,
    may_browse: true,
    may_manage: true,
};

const mira: Person = { id: 2, name: 'Mira', email: 'mira@example.test', role: 'editor', ability: 'view' };
const rudi: Person = { id: 4, name: 'Rudi', email: 'rudi@example.test', role: 'editor', ability: null };

async function choose(person: string, label: string) {
    fireEvent.click(screen.getByRole('combobox', { name: `Akses ${person}` }));
    const option = await screen.findByRole('option', { name: label });
    // A mouse picks an option by pressing on it, which Base UI waits for before it takes the click.
    fireEvent.pointerDown(option, { pointerType: 'mouse' });
    fireEvent.click(option);
}

describe('People', () => {
    it('says why the server refused, at the row of who it was for', async () => {
        const refused = 'Peran Hanya melihat hanya bisa diberi akses Lihat.';
        put.mockImplementation((_url, _data, answer) => answer?.onError?.({ ability: refused }));
        render(<People storage={kantor} people={[mira, rudi]} onClose={() => {}} />);

        // Rudi was made a viewer elsewhere while the dialog was open...
        await choose('Rudi', 'Lihat dan tulis');

        expect(put).toHaveBeenCalledWith(
            '/backup-destinations/7/access',
            { user_id: 4, ability: 'manage' },
            expect.anything(),
        );
        const row = screen.getByText('rudi@example.test').closest('li') as HTMLElement;
        expect(within(row).getByRole('alert').textContent).toBe(refused);
    });

    it('still says it once the answer took that person off the list', async () => {
        const refused = 'Rudi adalah admin, yang selalu bisa membuka semua penyimpanan.';
        put.mockImplementation((_url, _data, answer) => answer?.onError?.({ ability: refused }));
        const { rerender } = render(<People storage={kantor} people={[mira, rudi]} onClose={() => {}} />);

        await choose('Rudi', 'Lihat');
        // Rudi became an admin elsewhere, so the people that came back with the refusal no longer list Rudi...
        rerender(<People storage={kantor} people={[mira]} onClose={() => {}} />);

        expect(screen.getByRole('dialog').textContent).not.toContain('rudi@example.test');
        expect(within(screen.getByRole('dialog')).getByRole('alert').textContent).toBe(refused);
    });
});
