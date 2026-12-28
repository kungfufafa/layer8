import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vite-plus/test';

import Index from '@/pages/Inventory/Index';

const mock = vi.hoisted(() => ({
    url: '/domains',
    get: vi.fn(),
    post: vi.fn(),
    reload: vi.fn(),
    push: vi.fn(),
}));

vi.mock('@inertiajs/react', async (importOriginal) => ({
    ...(await importOriginal()),
    usePage: () => ({ url: mock.url, props: { user: { role: 'admin', sees_every_client: true }, directory: [] } }),
    router: {
        get: mock.get,
        post: mock.post,
        reload: mock.reload,
        push: mock.push,
        on: () => () => {},
    },
}));
vi.mock('@/components/page', () => ({
    Page: ({ children }: { children: React.ReactNode }) => children,
    Toolbar: ({ children }: { children: React.ReactNode }) => children,
    Empty: ({ children }: { children: React.ReactNode }) => children,
}));
vi.mock('@/components/inventory/attributes', () => ({ columnsOf: () => [] }));
vi.mock('@/components/inventory/item-form', () => ({ ItemForm: () => null }));
vi.mock('@/components/inventory/item-panel', () => ({ ItemPanel: () => null }));
vi.mock('@/components/inventory/server-connection-form', () => ({ ServerConnectionForm: () => null }));

const row = (id: number, changeable = true) => ({
    id,
    label: `site${id}.example`,
    values: { tags: 'merah', lifecycle: 'active' as const, notes: '', attributes: {} },
    links: {},
    hidden_links: {},
    changeable,
    not_applicable: [],
    related: [],
    projects: { ids: [], inherited: false },
    facts: null,
    confirmed: null,
    checked: null,
    relations: [],
});

const renderPage = (ids: number[], total = ids.length, selectable = total, perPage = 2, changeable = true) => (
    <Index
        type="domain"
        items={{ data: ids.map((id) => row(id, changeable)), total, per_page: perPage, current_page: 1 }}
        selectable={selectable}
        scope={null}
        problems={[]}
        newest={total || null}
        open_item={null}
        kinds={[]}
    />
);

afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.clearAllMocks();
    mock.url = '/domains';
});

it('unchecking the header after selecting every listed item clears the selection', () => {
    mock.reload.mockImplementation(
        ({ onSuccess }: { onSuccess?: (page: { props: { selection: unknown[] } }) => void }) => {
            onSuccess?.({
                props: {
                    selection: [1, 2, 3, 4].map((id) => ({
                        id,
                        label: `site${id}.example`,
                        confirmed: false,
                        dns_host: null,
                    })),
                },
            });
        },
    );

    render(renderPage([1, 2], 4, 4, 2));
    fireEvent.click(screen.getByLabelText('Pilih semua'));
    fireEvent.click(screen.getByText('Pilih semua 4'));
    expect(screen.getByText('Semua 4 dipilih')).toBeTruthy();

    fireEvent.click(screen.getByLabelText('Pilih semua'));
    expect(screen.queryByText(/dipilih/)).toBeNull();
    expect(screen.queryByText('Hapus')).toBeNull();
});

it('drops an item from the selection when it leaves the filtered list', () => {
    mock.url = '/domains?q=merah';
    const { rerender } = render(renderPage([1, 2], 2, 2, 50));
    fireEvent.click(screen.getByLabelText('Pilih site1.example'));
    fireEvent.click(screen.getByLabelText('Pilih site2.example'));
    expect(screen.getByText('Semua 2 dipilih')).toBeTruthy();

    rerender(renderPage([2], 1, 1, 50));
    expect(screen.queryByText('2 dipilih')).toBeNull();
    expect(screen.getByText('Semua 1 dipilih')).toBeTruthy();
    expect(screen.getByLabelText('Pilih site2.example')).toHaveProperty('ariaChecked', 'true');
});

it('does not keep a selected item that was edited out of the list', () => {
    mock.url = '/domains?q=merah&item=1&edit';
    const { rerender } = render(renderPage([1, 2], 2, 2, 50));
    fireEvent.click(screen.getByLabelText('Pilih site1.example'));
    expect(screen.getByText('Sudah dicek')).toBeTruthy();

    mock.url = '/domains?q=merah&item=1';
    rerender(renderPage([2], 1, 1, 50));
    expect(screen.queryByText('Sudah dicek')).toBeNull();
});

it('drops a selected item that can no longer be changed', () => {
    const { rerender } = render(renderPage([1, 2], 2, 2, 50));
    fireEvent.click(screen.getByLabelText('Pilih site1.example'));
    expect(screen.getByText('Sudah dicek')).toBeTruthy();

    rerender(renderPage([1, 2], 2, 1, 50, false));
    expect(screen.queryByText('Sudah dicek')).toBeNull();
});

it('keeps the selection when the list is only sorted again', () => {
    mock.url = '/domains?q=merah';
    const { rerender } = render(renderPage([1, 2], 2, 2, 50));
    fireEvent.click(screen.getByLabelText('Pilih site1.example'));
    expect(screen.getByText('Sudah dicek')).toBeTruthy();

    mock.url = '/domains?q=merah&sort=newest';
    rerender(renderPage([2], 2, 2, 1));
    expect(screen.getByText('Sudah dicek')).toBeTruthy();
});

it('does not let a pending search overwrite a later address', async () => {
    vi.useFakeTimers();
    render(renderPage([1, 2], 2, 2, 50));

    fireEvent.change(screen.getByPlaceholderText('Saring...'), { target: { value: 'toko' } });
    fireEvent.click(screen.getByRole('button', { name: 'Filter' }));
    fireEvent.click(screen.getByRole('menuitemcheckbox', { name: 'Aktif' }));

    const afterFilter = String(mock.get.mock.calls.at(-1)?.[0]);
    expect(afterFilter).toContain('q=toko');
    expect(afterFilter).toContain('status=');
    expect(afterFilter).not.toContain('status=planned,active');

    await act(() => vi.advanceTimersByTime(310));
    expect(String(mock.get.mock.calls.at(-1)?.[0])).toContain('status=');
    expect(mock.get.mock.calls.every(([url]) => String(url).includes('status='))).toBe(true);
});

it('cancels a pending search when the page is left', async () => {
    vi.useFakeTimers();
    const { unmount } = render(renderPage([1, 2], 2, 2, 50));
    fireEvent.change(screen.getByPlaceholderText('Saring...'), { target: { value: 'blue' } });
    unmount();
    await act(() => vi.advanceTimersByTime(310));
    expect(mock.get).not.toHaveBeenCalled();
});

it('puts the search box back to the address after Back or a sidebar visit', () => {
    mock.url = '/domains?q=merah';
    const { rerender } = render(renderPage([1], 1, 1, 50));
    expect((screen.getByPlaceholderText('Saring...') as HTMLInputElement).value).toBe('merah');

    mock.url = '/domains';
    rerender(renderPage([1, 2], 2, 2, 50));
    expect((screen.getByPlaceholderText('Saring...') as HTMLInputElement).value).toBe('');
});

it('keeps letters typed after the search address has already changed', async () => {
    vi.useFakeTimers();
    const { rerender } = render(renderPage([1, 2], 2, 2, 50));

    fireEvent.change(screen.getByPlaceholderText('Saring...'), { target: { value: 'to' } });
    await act(() => vi.advanceTimersByTime(310));
    fireEvent.change(screen.getByPlaceholderText('Saring...'), { target: { value: 'toko' } });

    mock.url = '/domains?q=to';
    rerender(renderPage([1], 1, 1, 50));
    expect((screen.getByPlaceholderText('Saring...') as HTMLInputElement).value).toBe('toko');
});
