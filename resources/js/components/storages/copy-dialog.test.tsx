import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vite-plus/test';

import { CopyDialog } from '@/components/storages/copy-dialog';
import type { CopyTarget, Storage, StorageEntry } from '@/types/storages';

const { answers, request } = vi.hoisted(() => {
    const answers = new Map<string, (body: object) => void>();
    const request = vi.fn(
        (_method: string, url: string) =>
            new Promise((resolve) => answers.set(url, (body) => resolve({ json: () => Promise.resolve(body) }))),
    );

    return { answers, request };
});

vi.mock('@/lib/http', async (original) => ({
    ...(await original<typeof import('@/lib/http')>()),
    request,
}));

afterEach(() => {
    cleanup();
    answers.clear();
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

const arsip: CopyTarget = { id: 9, name: 'Arsip S3', free_bytes: null };

const folder = (path: string): StorageEntry => ({
    name: path.split('/').pop() ?? path,
    path,
    is_folder: true,
    size: null,
    modified_at: null,
    is_backup: false,
    holds_backups: false,
});

const foldersOf = (path: string) => `/backup-destinations/9/folders?path=${encodeURIComponent(path)}`;

async function answer(path: string, folders: StorageEntry[]) {
    await act(async () => answers.get(foldersOf(path))?.({ folders }));
}

describe('CopyDialog', () => {
    it('lists the folders of the open folder only, also when an earlier answer comes late', async () => {
        render(<CopyDialog storage={kantor} entry={folder('kantor/laporan')} targets={[arsip]} onClose={() => {}} />);
        await answer('', [folder('hak'), folder('masuk')]);

        fireEvent.click(screen.getByRole('button', { name: 'hak' }));
        const trail = screen.getByRole('navigation', { name: 'Folder tujuan' });
        fireEvent.click(within(trail).getByRole('button', { name: 'Arsip S3' }));
        await answer('hak', [folder('hak/lama')]);

        expect(screen.queryByRole('button', { name: 'lama' })).toBeNull();
        expect(screen.getByText('Memuat folder...')).toBeTruthy();

        await answer('', [folder('hak'), folder('masuk')]);
        expect(screen.getByRole('button', { name: 'masuk' })).toBeTruthy();
        expect(screen.getByText('Disalin ke Arsip S3.')).toBeTruthy();
    });
});
