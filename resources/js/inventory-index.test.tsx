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

const renderPage = (
    ids: number[],
    total = ids.length,
    selectable = total,
    perPage = 2,
    changeable = true,
    {
        currentPage = 1,
        openItem = null as ReturnType<typeof row> | null,
        openItemListed = undefined as boolean | undefined,
    } = {},
) => (
    <Index
        type="domain"
        items={{ data: ids.map((id) => row(id, changeable)), total, per_page: perPage, current_page: currentPage }}
        selectable={selectable}
        scope={null}
        problems={[]}
        newest={total || null}
        open_item={openItem}
        open_item_listed={openItemListed}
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

it('keeps all selected items when per_page changes and clears all on header uncheck', () => {
    const all100 = Array.from({ length: 100 }, (_, i) => i + 1);
    mock.reload.mockImplementation(
        ({ onSuccess }: { onSuccess?: (page: { props: { selection: unknown[] } }) => void }) => {
            onSuccess?.({
                props: {
                    selection: all100.map((id) => ({
                        id,
                        label: `site${id}.example`,
                        confirmed: false,
                        dns_host: null,
                    })),
                },
            });
        },
    );

    const { rerender } = render(renderPage(all100.slice(0, 50), 100, 100, 50));
    fireEvent.click(screen.getByLabelText('Pilih semua'));
    fireEvent.click(screen.getByText('Pilih semua 100'));
    expect(screen.getByText('Semua 100 dipilih')).toBeTruthy();

    mock.url = '/domains?page=1&per_page=25';
    rerender(renderPage(all100.slice(0, 25), 100, 100, 25));
    expect(screen.getByText('Semua 100 dipilih')).toBeTruthy();

    fireEvent.click(screen.getByLabelText('Pilih semua'));
    expect(screen.queryAllByText(/dipilih/)).toHaveLength(0);
    expect(screen.queryByText('Hapus')).toBeNull();
});

it('clears off-page selection on header uncheck even after selectable grows', () => {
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

    const { rerender } = render(renderPage([1, 2], 4, 4, 2));
    fireEvent.click(screen.getByLabelText('Pilih semua'));
    fireEvent.click(screen.getByText('Pilih semua 4'));
    expect(screen.getByText('Semua 4 dipilih')).toBeTruthy();

    rerender(renderPage([1, 2], 5, 5, 2));
    fireEvent.click(screen.getByLabelText('Pilih semua'));
    expect(screen.queryAllByText(/dipilih/)).toHaveLength(0);
    expect(screen.queryByText('Hapus')).toBeNull();
});

it('clears off-page selection when toggling the header across pages or after sorting', () => {
    const { rerender } = render(renderPage([1, 2], 6, 6, 2));
    fireEvent.click(screen.getByLabelText('Pilih semua'));
    expect(screen.getByText('2 dipilih')).toBeTruthy();

    mock.url = '/domains?page=2';
    rerender(renderPage([3, 4], 6, 6, 2, true, { currentPage: 2 }));
    const header = screen.getByLabelText('Pilih semua');
    fireEvent.click(header);
    expect(screen.getByText('4 dipilih')).toBeTruthy();
    fireEvent.click(header);
    expect(screen.queryAllByText(/dipilih/)).toHaveLength(0);

    mock.url = '/domains';
    rerender(renderPage([1, 2], 6, 6, 2));
    fireEvent.click(screen.getByLabelText('Pilih site1.example'));
    expect(screen.getByText('1 dipilih')).toBeTruthy();

    mock.url = '/domains?sort=newest';
    rerender(renderPage([6, 5], 6, 6, 2));
    fireEvent.click(screen.getByLabelText('Pilih semua'));
    expect(screen.getByText('3 dipilih')).toBeTruthy();
    fireEvent.click(screen.getByLabelText('Pilih semua'));
    expect(screen.queryAllByText(/dipilih/)).toHaveLength(0);
});

it('unchecks only the single row on a 1-row last page while header uncheck clears all', () => {
    mock.reload.mockImplementation(
        ({ onSuccess }: { onSuccess?: (page: { props: { selection: unknown[] } }) => void }) => {
            onSuccess?.({
                props: {
                    selection: [1, 2, 3, 4, 5].map((id) => ({
                        id,
                        label: `site${id}.example`,
                        confirmed: false,
                        dns_host: null,
                    })),
                },
            });
        },
    );

    const { rerender } = render(renderPage([1, 2], 5, 5, 2));
    fireEvent.click(screen.getByLabelText('Pilih semua'));
    fireEvent.click(screen.getByText('Pilih semua 5'));

    mock.url = '/domains?page=3';
    rerender(renderPage([5], 5, 5, 2, true, { currentPage: 3 }));
    fireEvent.click(screen.getByLabelText('Pilih site5.example'));
    expect(screen.getByText('4 dipilih')).toBeTruthy();

    fireEvent.click(screen.getByLabelText('Pilih site5.example'));
    expect(screen.getByText('Semua 5 dipilih')).toBeTruthy();

    fireEvent.click(screen.getByLabelText('Pilih semua'));
    expect(screen.queryAllByText(/dipilih/)).toHaveLength(0);
});

it('drops an edited off-page open item without dropping shifted visible items', () => {
    mock.url = '/domains?q=merah';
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

    const { rerender } = render(renderPage([1, 2], 4, 4, 2));
    fireEvent.click(screen.getByLabelText('Pilih semua'));
    fireEvent.click(screen.getByText('Pilih semua 4'));

    mock.url = '/domains?q=merah&item=1&page=2&edit';
    rerender(renderPage([3, 4], 4, 4, 2, true, { currentPage: 2, openItem: row(1) }));

    mock.url = '/domains?q=merah&item=1&page=2';
    rerender(renderPage([4], 3, 3, 2, true, { currentPage: 2, openItem: row(1) }));

    fireEvent.click(screen.getByText('Hapus'));
    const dialogText = screen.getByRole('alertdialog').textContent ?? '';
    expect(dialogText).not.toContain('site1.example');
    expect(dialogText).toContain('site2.example');
    expect(dialogText).toContain('site3.example');
    expect(dialogText).toContain('site4.example');
});

it('does not treat a page with zero changeable rows as selected', () => {
    const { rerender } = render(renderPage([1, 2], 4, 2, 2));
    fireEvent.click(screen.getByLabelText('Pilih site1.example'));
    expect(screen.getByText('1 dipilih')).toBeTruthy();

    mock.url = '/domains?page=2';
    rerender(renderPage([3, 4], 4, 2, 2, false, { currentPage: 2 }));
    expect(screen.queryByText('Pilih semua 2')).toBeNull();

    fireEvent.click(screen.getByLabelText('Pilih semua'));
    expect(screen.queryAllByText(/dipilih/)).toHaveLength(0);
});

it('cancels a pending search and syncs input when url q changes externally', async () => {
    vi.useFakeTimers();
    mock.url = '/domains?q=merah';
    const { rerender } = render(renderPage([1], 1, 1, 50));

    const input = screen.getByPlaceholderText('Saring...') as HTMLInputElement;
    fireEvent.change(input, { target: { value: 'toko' } });

    mock.url = '/domains?q=biru';
    rerender(renderPage([2], 1, 1, 50));

    await act(() => vi.advanceTimersByTime(310));
    expect(input.value).toBe('biru');
    expect(mock.get).not.toHaveBeenCalled();
});

it('does not emit a trailing question mark when clearing all query parameters', async () => {
    vi.useFakeTimers();
    mock.url = '/domains?q=merah';
    render(renderPage([1], 1, 1, 50));

    fireEvent.change(screen.getByPlaceholderText('Saring...'), { target: { value: '' } });
    await act(() => vi.advanceTimersByTime(310));

    expect(mock.get).toHaveBeenCalledWith('/domains', {}, expect.any(Object));
});
