import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vite-plus/test';

import { ProblemMenu } from '@/components/inventory/problem-menu';
import { MonitorMenu } from '@/components/monitors/monitor-menu';
import { ChatPanelContext } from '@/hooks/use-chat-panel';
import { queryOf } from '@/lib/navigation';
import type { Problem } from '@/types/inventory';
import type { WatchedMonitor } from '@/types/monitors';

const mock = vi.hoisted(() => ({
    role: 'editor',
    post: vi.fn(),
    success: vi.fn(),
    error: vi.fn(),
    askAbout: vi.fn(),
}));

vi.mock('sonner', () => ({ toast: { success: mock.success, error: mock.error } }));
vi.mock('@inertiajs/react', async (original) => ({
    ...(await original<typeof import('@inertiajs/react')>()),
    usePage: () => ({
        url: '/problems?kind=not_answering',
        props: {
            user: { role: mock.role, closed: [] },
            directory: [
                { entity_type: 'subdomain', id: 4, label: 'app.example.com', projects: [3] },
                { entity_type: 'project', id: 3, label: 'Toko Online', projects: [3] },
            ],
        },
    }),
    router: { post: mock.post, delete: vi.fn() },
}));

const problem: Problem = {
    code: 'not_answering',
    severity: 'error',
    entity: { entity_type: 'subdomain', id: 4 },
    label: 'app.example.com',
    host: null,
    values: { reason: 'Terlalu lama tidak menjawab.' },
};

const up = {
    id: 9,
    name: 'app.example.com',
    entity: { entity_type: 'subdomain', id: 4 },
    place: 'server-1',
    status: 'up',
    is_paused: false,
    failing_since: null,
    failure: null,
    runbook_url: null,
    incident_url: null,
    changeable: true,
} as WatchedMonitor;
const down = {
    ...up,
    status: 'down',
    failing_since: '2026-12-24T07:02:00Z',
    failure: 'Terlalu lama tidak menjawab.',
} as WatchedMonitor;

const trigger = () => screen.getByRole('button', { name: /^Aksi untuk app\.example\.com/ });

/** Opens the menu, and says which items it has. */
async function itemsOf(menu: React.ReactNode) {
    render(
        <ChatPanelContext value={{ isChatting: false, setIsChatting: () => {}, draft: null, askAbout: mock.askAbout }}>
            {menu}
        </ChatPanelContext>,
    );
    fireEvent.click(trigger());
    await screen.findByRole('menuitem', { name: 'Tanya AI' });

    return screen.getAllByRole('menuitem').map(({ textContent }) => textContent?.trim());
}

const item = (name: string) => screen.getByRole('menuitem', { name });

beforeEach(() => {
    mock.role = 'editor';
});

afterEach(() => {
    cleanup();
    vi.clearAllMocks();
    Reflect.deleteProperty(navigator, 'clipboard');
});

describe('ProblemMenu', () => {
    it('offers to plan work only to who may change the item, for what goes quiet then', async () => {
        expect(await itemsOf(<ProblemMenu problem={problem} />)).toEqual([
            'Salin ringkasan',
            'Tanya AI',
            'Buat pemeliharaan',
        ]);
        cleanup();

        const withoutWork = ['Salin ringkasan', 'Tanya AI'];
        expect(await itemsOf(<ProblemMenu problem={{ ...problem, is_unchangeable: true }} />)).toEqual(withoutWork);
        cleanup();
        expect(await itemsOf(<ProblemMenu problem={{ ...problem, code: 'profile_owner' }} />)).toEqual(withoutWork);
        cleanup();

        mock.role = 'viewer';
        expect(await itemsOf(<ProblemMenu problem={problem} />)).toEqual(withoutWork);
    });

    it('fills in the window, and leads back to the same list', async () => {
        await itemsOf(<ProblemMenu problem={problem} />);
        const query = queryOf(item('Buat pemeliharaan').getAttribute('href')!);

        expect(query.get('target')).toBe('project:3');
        expect(query.get('reason')).toBe('Menangani app.example.com: mati');
        expect(query.get('back')).toBe('/problems?kind=not_answering');
    });

    it('copies a summary, and says so', async () => {
        const writeText = vi.fn((_text: string) => Promise.resolve());
        Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
        await itemsOf(<ProblemMenu problem={problem} />);

        await act(async () => {
            fireEvent.click(item('Salin ringkasan'));
        });

        expect(writeText.mock.calls[0][0]).toContain('🔴 app.example.com: mati\nTerlalu lama tidak menjawab.');
        expect(writeText.mock.calls[0][0]).toContain(`Layer8: ${window.location.origin}/subdomains?item=4`);
        expect(mock.success).toHaveBeenCalledWith('Ringkasan tersalin.');
    });

    it('says how to get copying to work where the browser has no clipboard', async () => {
        await itemsOf(<ProblemMenu problem={problem} />);

        await act(async () => {
            fireEvent.click(item('Salin ringkasan'));
        });

        expect(mock.success).not.toHaveBeenCalled();
        expect(mock.error).toHaveBeenCalledWith(
            'Tidak bisa menyalin otomatis. Buka Layer8 lewat HTTPS, lalu coba lagi.',
        );
    });
});

describe('MonitorMenu', () => {
    it('lets a viewer tell others and ask, but change nothing', async () => {
        mock.role = 'viewer';
        expect(await itemsOf(<MonitorMenu monitor={down} />)).toEqual(['Salin ringkasan', 'Tanya AI']);
        cleanup();
        expect(await itemsOf(<MonitorMenu monitor={up} />)).toEqual(['Tanya AI']);
    });

    it('keeps an editor from changing what another client uses too', async () => {
        expect(await itemsOf(<MonitorMenu monitor={{ ...down, changeable: false }} />)).toEqual([
            'Salin ringkasan',
            'Tanya AI',
        ]);
    });

    it('starts what an editor may change with checking again, unless it is paused', async () => {
        expect(await itemsOf(<MonitorMenu monitor={{ ...up, entity: null }} />)).toEqual([
            'Tanya AI',
            'Buat pemeliharaan',
            'Cek sekarang',
            'Jeda',
            'Ubah',
            'Berhenti pantau',
        ]);
        cleanup();
        expect(await itemsOf(<MonitorMenu monitor={{ ...up, is_paused: true }} />)).toEqual([
            'Tanya AI',
            'Buat pemeliharaan',
            'Lanjutkan',
            'Ganti alamat yang dicek',
        ]);
    });

    it.each([
        ['paused', { ...down, is_paused: true, failing_since: null }],
        ['up again', { ...down, status: 'up', failing_since: null }],
    ] as [string, WatchedMonitor][])('leaves an old failure out of one that is %s', async (_state, monitor) => {
        expect(await itemsOf(<MonitorMenu monitor={monitor} />)).not.toContain('Salin ringkasan');
        const query = queryOf(item('Buat pemeliharaan').getAttribute('href')!);
        expect(query.get('reason')).toBe('Pemeliharaan app.example.com');

        fireEvent.click(item('Tanya AI'));
        expect(mock.askAbout).toHaveBeenCalledWith('Seberapa sering app.example.com mati belakangan ini?');
    });

    it('asks the AI about what is wrong, without sending it', async () => {
        await itemsOf(<MonitorMenu monitor={down} />);
        fireEvent.click(item('Tanya AI'));

        expect(mock.askAbout).toHaveBeenCalledWith(
            expect.stringContaining('app.example.com: mati\nTerlalu lama tidak menjawab.'),
        );
        expect(mock.post).not.toHaveBeenCalled();
    });

    it('checks once at a time, and shows that it is busy', async () => {
        await itemsOf(<MonitorMenu monitor={up} />);
        fireEvent.click(item('Cek sekarang'));

        const [url, data, options] = mock.post.mock.calls[0];
        expect([url, data]).toEqual(['/monitors/9/check', {}]);
        expect(options).toMatchObject({ preserveScroll: true, only: ['monitors', 'checked_at'] });

        act(() => {
            options.onStart();
        });
        expect(trigger().getAttribute('aria-busy')).toBe('true');
        expect(trigger().querySelector('.animate-spin')).toBeTruthy();

        fireEvent.click(trigger());
        const again = await screen.findByRole('menuitem', { name: 'Mengecek...' });
        expect(again.getAttribute('aria-disabled')).toBe('true');
        fireEvent.click(again);
        expect(mock.post).toHaveBeenCalledTimes(1);

        act(() => {
            options.onFinish();
        });
        expect(trigger().getAttribute('aria-busy')).toBe('false');
    });

    it('checks once at a time when it is both in the list and in the panel', async () => {
        render(
            <>
                <MonitorMenu monitor={up} />
                <MonitorMenu monitor={up} />
                <MonitorMenu monitor={{ ...up, id: 10, name: 'db-1' }} />
            </>,
        );
        const [inList, inPanel] = screen.getAllByRole('button', { name: 'Aksi untuk app.example.com' });
        const another = screen.getByRole('button', { name: 'Aksi untuk db-1' });
        const clickCheck = async (menu: HTMLElement) => {
            fireEvent.click(menu);
            fireEvent.click(await screen.findByRole('menuitem', { name: /^(Cek sekarang|Mengecek\.\.\.)$/ }));
        };

        await clickCheck(inList);
        const { onStart, onFinish } = mock.post.mock.calls[0][2];
        act(() => {
            onStart();
        });
        expect(inList.getAttribute('aria-busy')).toBe('true');
        expect(inPanel.getAttribute('aria-busy')).toBe('true');
        expect(another.getAttribute('aria-busy')).toBe('false');

        await clickCheck(inPanel);
        expect(mock.post).toHaveBeenCalledTimes(1);

        act(() => {
            onFinish();
        });
        expect(inPanel.getAttribute('aria-busy')).toBe('false');
        fireEvent.click(screen.getByRole('menuitem', { name: 'Cek sekarang' }));
        expect(mock.post).toHaveBeenCalledTimes(2);
    });

    it('says why the server refused to check', async () => {
        await itemsOf(<MonitorMenu monitor={up} />);
        fireEvent.click(item('Cek sekarang'));
        const { onError } = mock.post.mock.calls[0][2];

        onError({ monitor: 'Baru saja dicek. Coba lagi sebentar.' });
        expect(mock.error).toHaveBeenLastCalledWith('Baru saja dicek. Coba lagi sebentar.');

        onError({});
        expect(mock.error).toHaveBeenLastCalledWith('Gagal mengecek sekarang.');
    });
});
