import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vite-plus/test';

import { StorageCard } from '@/components/storages/storage-card';
import type { Storage } from '@/types/storages';

const remove = vi.hoisted(() =>
    vi.fn((_url: string, _options?: { onError?: (errors: Record<string, string>) => void }) => {}),
);

vi.mock('@inertiajs/react', async (original) => ({
    ...(await original<typeof import('@inertiajs/react')>()),
    usePage: () => ({ props: { user: { role: 'admin', closed: [] } } }),
    router: { delete: remove, post: vi.fn(), get: vi.fn() },
}));

afterEach(() => {
    cleanup();
    vi.clearAllMocks();
});

const drive: Storage = {
    id: 7,
    name: 'Drive Kantor',
    kind: 'drive',
    access: 'all_files',
    settings: { client_id: 'layer8' },
    folder: 'arsip',
    checked_at: '2026-12-27T02:00:00Z',
    failure: null,
    failing_since: null,
    used_bytes: null,
    free_bytes: null,
    total_bytes: null,
    usage_read_at: null,
    encryption_key_id: 3,
    may_browse: true,
    may_manage: true,
};

function Card(props: Partial<Parameters<typeof StorageCard>[0]>) {
    return (
        <StorageCard
            storage={drive}
            storages={[drive]}
            hasNewHostKey={false}
            usedBy={[]}
            keyCount={2}
            removal={{ kept: 3, forgotten: 1 }}
            hasSelfBackup
            callbacks={{ google: '', microsoft: '' }}
            {...props}
        />
    );
}

const openMenu = () => fireEvent.click(screen.getByRole('button', { name: 'Atur Drive Kantor' }));

describe('StorageCard', () => {
    it('says whether new backups are encrypted, and that Drive keeps what retention deletes', () => {
        render(<Card />);

        expect(screen.getByText('Backup baru terenkripsi')).toBeTruthy();
        expect(screen.getByText(/masuk tempat sampah Google Drive/)).toBeTruthy();
    });

    it('offers an admin to renew or stop the encryption, and to show the keys it keeps', async () => {
        render(<Card />);
        openMenu();

        for (const item of ['Ganti kunci enkripsi', 'Berhenti mengenkripsi', 'Tampilkan kunci']) {
            expect(await screen.findByRole('menuitem', { name: item })).toBeTruthy();
        }
        expect(screen.queryByRole('menuitem', { name: 'Enkripsi backup baru' })).toBeNull();
    });

    it('tells what removing it does to the backups and keys, and why the server refused', async () => {
        remove.mockImplementation((_url, options) =>
            options?.onError?.({ destination: 'Salinan kedua backup dibuat di sini.' }),
        );
        render(<Card />);
        openMenu();
        fireEvent.click(await screen.findByRole('menuitem', { name: 'Hapus' }));

        expect(screen.getByText(/3 backup yang salinannya sudah sampai tetap tercatat/)).toBeTruthy();
        expect(screen.getByText(/1 backup tanpa salinan tidak tercatat lagi/)).toBeTruthy();
        expect(
            screen.getByText(/Kunci enkripsinya tetap bisa ditampilkan admin dengan nama Drive Kantor/),
        ).toBeTruthy();

        fireEvent.click(screen.getByRole('button', { name: 'Hapus' }));

        expect(remove).toHaveBeenCalledWith('/backup-destinations/7', expect.anything());
        expect(screen.getByRole('alert').textContent).toBe('Salinan kedua backup dibuat di sini.');
        expect(screen.getByRole('alertdialog')).toBeTruthy();
    });

    it('names the schedules that still use it, first or second, instead of removing it', async () => {
        render(<Card usedBy={['toko', 'Layer8']} />);
        openMenu();
        fireEvent.click(await screen.findByRole('menuitem', { name: 'Hapus' }));

        expect(screen.getByText('Drive Kantor masih dipakai')).toBeTruthy();
        expect(screen.getByText(/Pindahkan dulu backup toko, Layer8/)).toBeTruthy();
        expect(screen.queryByRole('button', { name: 'Hapus' })).toBeNull();
    });
});
