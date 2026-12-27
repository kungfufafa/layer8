import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vite-plus/test';

import { useUploads } from '@/hooks/use-uploads';
import type { StorageEntry } from '@/types/storages';

vi.mock('@inertiajs/react', () => ({ router: { reload: vi.fn() } }));

/** A request that sends a file, which the test answers by hand. */
class Sending {
    static all: Sending[] = [];
    url = '';
    status = 0;
    responseText = '';
    upload: { onprogress?: (event: { loaded: number }) => void; onload?: () => void } = {};
    onload?: () => void;
    onerror?: () => void;
    onabort?: () => void;

    open(_method: string, url: string) {
        this.url = url;
    }

    setRequestHeader() {}

    send() {
        Sending.all.push(this);
    }

    abort() {
        this.onabort?.();
    }
}

/** Answers which names are taken with these, and remembers what was asked. */
function taken(entries: Partial<StorageEntry>[]) {
    const asked: string[] = [];
    vi.stubGlobal('fetch', async (url: string) => {
        asked.push(url);

        return { status: 200, ok: true, type: 'basic', json: async () => ({ taken: entries }) };
    });

    return asked;
}

function Uploader({ files }: { files: File[] }) {
    const uploads = useUploads({ storage: 1, folder: 'arsip', limit: 1024 });

    return (
        <>
            <button onClick={() => void uploads.add(files)}>Tambah</button>
            {uploads.progress}
        </>
    );
}

beforeEach(() => {
    Sending.all = [];
    vi.stubGlobal('XMLHttpRequest', Sending);
});

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
});

describe('useUploads', () => {
    it('says that a file is being saved once every byte went, and no longer offers to cancel it', async () => {
        taken([]);
        render(<Uploader files={[new File(['isi!'], 'laporan.pdf')]} />);

        fireEvent.click(screen.getByText('Tambah'));
        await waitFor(() => expect(Sending.all).toHaveLength(1));
        expect(screen.getByRole('button', { name: 'Batalkan laporan.pdf' })).toBeTruthy();

        act(() => {
            Sending.all[0].upload.onprogress?.({ loaded: 4 });
            Sending.all[0].upload.onload?.();
        });

        expect(screen.getByText(/Menyimpan/)).toBeTruthy();
        expect(screen.queryByRole('button', { name: 'Batalkan laporan.pdf' })).toBeNull();
    });

    it('asks the server which names are taken before sending, and replaces only what someone chose to', async () => {
        const asked = taken([{ name: 'catatan.txt', is_folder: false, is_backup: false }]);
        render(<Uploader files={[new File(['a'], 'catatan.txt'), new File(['b'], 'baru.txt')]} />);

        fireEvent.click(screen.getByText('Tambah'));

        await screen.findByText('Ganti catatan.txt?');
        expect(asked).toEqual(['/backup-destinations/1/names?path=arsip&names%5B%5D=catatan.txt&names%5B%5D=baru.txt']);
        expect(Sending.all.map(({ url }) => url)).toEqual(['/backup-destinations/1/files?path=arsip%2Fbaru.txt']);

        fireEvent.click(screen.getByRole('button', { name: 'Ganti' }));
        act(() => {
            Sending.all[0].status = 200;
            Sending.all[0].onload?.();
        });

        await waitFor(() =>
            expect(Sending.all.map(({ url }) => url)).toEqual([
                '/backup-destinations/1/files?path=arsip%2Fbaru.txt',
                '/backup-destinations/1/files?path=arsip%2Fcatatan.txt&replace=true',
            ]),
        );
    });

    it('never sends a file whose name a folder or a backup has', async () => {
        const asked = taken([
            { name: 'laporan', is_folder: true, is_backup: false },
            { name: 'layer8-2026.sqlite.gz', is_folder: false, is_backup: true },
        ]);
        render(<Uploader files={[new File(['a'], 'laporan'), new File(['b'], 'layer8-2026.sqlite.gz')]} />);

        fireEvent.click(screen.getByText('Tambah'));
        await waitFor(() => expect(asked).toHaveLength(1));
        await act(async () => {});

        expect(screen.queryByText(/^Ganti/)).toBeNull();
        expect(Sending.all).toEqual([]);
    });
});
