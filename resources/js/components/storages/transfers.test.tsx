import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vite-plus/test';

import { TransferList } from '@/components/storages/transfers';
import type { Transfer } from '@/types/storages';

interface Visit {
    method: string;
    onError?: (errors: Record<string, string>) => void;
}

const { visit, start, stop } = vi.hoisted(() => ({
    visit: vi.fn((_url: string, _visit: Visit) => {}),
    start: vi.fn(),
    stop: vi.fn(),
}));

vi.mock('@inertiajs/react', async (original) => ({
    ...(await original<typeof import('@inertiajs/react')>()),
    router: { visit },
    usePoll: () => ({ start, stop }),
}));

afterEach(() => {
    cleanup();
    vi.clearAllMocks();
});

const copy = (changes: Partial<Transfer>): Transfer => ({
    id: 1,
    source: 'Kantor',
    target: 'Arsip S3',
    source_path: 'kantor/laporan',
    target_folder: 'masuk',
    is_folder: true,
    replaces: false,
    status: 'succeeded',
    bytes_done: 2048,
    bytes_total: 2048,
    files_done: 2,
    files_total: 2,
    files_skipped: 0,
    speed: 0,
    failure: null,
    detail: null,
    left_out: [],
    left_out_count: 0,
    is_stopping: false,
    may_cancel: false,
    may_retry: false,
    created_at: '2026-12-27T02:00:00Z',
    finished_at: '2026-12-27T02:01:00Z',
    ...changes,
});

describe('TransferList', () => {
    it('asks the server again only while a copy waits or runs', () => {
        const { rerender } = render(<TransferList transfers={[copy({})]} waits_for_worker={false} />);
        expect(start).not.toHaveBeenCalled();

        rerender(<TransferList transfers={[copy({}), copy({ id: 2, status: 'running' })]} waits_for_worker={false} />);
        expect(start).toHaveBeenCalledOnce();

        rerender(<TransferList transfers={[copy({}), copy({ id: 2 })]} waits_for_worker={false} />);
        expect(stop).toHaveBeenCalled();
    });

    it('says why the server refused, at the copy it was about', () => {
        const refused = 'Salinan ini sudah selesai.';
        visit.mockImplementation((_url, answer) => answer.onError?.({ transfer: refused }));
        render(
            <TransferList
                transfers={[
                    copy({ id: 3, status: 'running', may_cancel: true }),
                    copy({ id: 4, status: 'running', may_cancel: true }),
                ]}
                waits_for_worker={false}
            />,
        );
        const [first, second] = screen.getAllByRole('listitem');

        fireEvent.click(within(first).getByRole('button', { name: 'Hentikan' }));

        expect(visit).toHaveBeenCalledWith('/storage-transfers/3', expect.objectContaining({ method: 'delete' }));
        expect(within(first).getByRole('alert').textContent).toBe(refused);
        expect(within(second).queryByRole('alert')).toBeNull();
    });

    it('names the files that stayed behind, and how many more there are', () => {
        render(
            <TransferList
                transfers={[
                    copy({
                        left_out: [
                            { path: 'laporan/a/b.txt', reason: 'Namanya tidak bisa dipakai di tujuan.' },
                            { path: 'laporan/dua.txt', reason: 'Ada dua file dengan nama ini.' },
                        ],
                        left_out_count: 52,
                    }),
                ]}
                waits_for_worker={false}
            />,
        );

        expect(screen.getByText('52 file tidak ikut tersalin')).toBeTruthy();
        expect(screen.getByText('laporan/a/b.txt')).toBeTruthy();
        expect(screen.getByText('dan 50 lainnya')).toBeTruthy();
    });

    it('offers cancel and retry only when the server allows them', () => {
        render(
            <TransferList
                transfers={[
                    copy({ id: 1, status: 'failed', may_retry: true }),
                    copy({ id: 2, status: 'cancelled', may_retry: false }),
                    copy({ id: 3, status: 'waiting', may_cancel: false }),
                ]}
                waits_for_worker={false}
            />,
        );
        const [first, second, third] = screen.getAllByRole('listitem');

        fireEvent.click(within(first).getByRole('button', { name: 'Coba lagi' }));
        expect(visit).toHaveBeenCalledWith('/storage-transfers/1/retry', expect.objectContaining({ method: 'post' }));
        expect(within(first).getByText(/Coba lagi melanjutkan dari situ\./)).toBeTruthy();

        expect(within(second).queryByRole('button', { name: 'Coba lagi' })).toBeNull();
        expect(within(second).queryByText(/Coba lagi melanjutkan dari situ\./)).toBeNull();
        expect(within(second).getByText(/File yang sudah tersalin tetap ada di tujuan/)).toBeTruthy();

        expect(within(third).queryByRole('button', { name: 'Hentikan' })).toBeNull();
    });
});
