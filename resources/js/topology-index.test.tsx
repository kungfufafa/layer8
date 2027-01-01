import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, expect, it, vi } from 'vite-plus/test';

import Index from '@/pages/Topology/Index';

const mock = vi.hoisted(() => ({
    url: '/topology',
    scope: undefined as unknown,
    queries: [] as string[],
    focus: null as string[] | null,
}));

vi.mock('@inertiajs/react', async (importOriginal) => ({
    ...(await importOriginal()),
    usePage: () => ({
        url: mock.url,
        props: { user: { role: 'admin', sees_every_client: true, closed: [] }, directory: [] },
    }),
    Link: ({ href, children }: { href: string; children: React.ReactNode }) => <a href={href}>{children}</a>,
}));
vi.mock('@/hooks/use-scope', () => ({ useScope: () => ({ scope: mock.scope }) }));
vi.mock('@/components/page', () => ({
    Page: ({ children }: { children: React.ReactNode }) => <div>{children}</div>,
    Toolbar: ({ children }: { children: React.ReactNode }) => <div>{children}</div>,
    Empty: ({ children }: { children: React.ReactNode }) => <div>{children}</div>,
}));
vi.mock('@/components/topology/canvas', () => ({
    TopologyCanvas: ({ view }: { view: { items: Array<{ id: string }> } }) => (
        <pre data-testid="map">{view.items.map((item) => item.id).join(' ')}</pre>
    ),
}));
vi.mock('@/lib/topology-layout', () => ({ arrange: async () => ({ placed: [], routes: new Map() }) }));

beforeEach(() => {
    vi.stubGlobal('fetch', async (path: string) => {
        mock.queries.push(decodeURIComponent(path.split('?')[1] ?? ''));
        const problems = path.includes('problems=1');

        return new Response(
            JSON.stringify({
                items: problems
                    ? [
                          {
                              id: 'bad',
                              parentId: null,
                              group: false,
                              layer: 'dns',
                              title: 'bad',
                              problem: true,
                              entityType: null,
                              entityId: null,
                          },
                      ]
                    : [
                          {
                              id: 'internet',
                              parentId: null,
                              group: false,
                              layer: 'internet',
                              title: 'Internet',
                              problem: false,
                              entityType: mock.focus ? 'dns_record' : null,
                              entityId: mock.focus ? 10 : null,
                          },
                      ],
                edges: [],
                open: [],
                focus: mock.focus,
                subdomains: [{ id: 1, host: 'ada.example' }],
            }),
        );
    });
});

afterEach(() => {
    cleanup();
    mock.queries = [];
    mock.scope = undefined;
    mock.focus = null;
    mock.url = '/topology';
});

it('a hostname that exists gets a detail link even when its node is a dns_record', async () => {
    mock.url = '/topology?subdomain=1';
    mock.focus = ['internet'];
    render(<Index />);
    await waitFor(() => screen.getByText('Buka detail'));
    expect(screen.getByText('Buka detail').closest('a')?.getAttribute('href')).toBe('/subdomains?item=1');
});

it('a hostname that does not exist is not in focus and has no detail link', async () => {
    mock.url = '/topology?subdomain=999999';
    render(<Index />);
    await waitFor(() => screen.getByTestId('map'));
    expect(screen.queryByText('Buka detail')).toBeNull();
    expect(screen.queryByText('Tampilkan semua')).toBeNull();
});

it('a node that does not exist is not shown as the focus', async () => {
    mock.url = '/topology?node=ngawur-123';
    render(<Index />);
    await waitFor(() => screen.getByTestId('map'));
    expect(screen.queryByText('ngawur-123')).toBeNull();
    expect(screen.queryByText('Tampilkan semua')).toBeNull();
});

it('a cleared focus stays cleared after choosing another client', async () => {
    mock.url = '/topology?subdomain=1';
    mock.focus = ['internet'];
    const { rerender } = render(<Index />);
    await waitFor(() => screen.getByTestId('map'));
    await act(async () => {
        fireEvent.click(screen.getByText('Tampilkan semua'));
    });
    await waitFor(() => expect(mock.queries.at(-1)).toBe(''));
    mock.scope = { entity_type: 'client', id: 7, label: 'Klien lain' };
    rerender(<Index />);
    await waitFor(() => expect(mock.queries.at(-1)).toContain('project=client:7'));
    expect(mock.queries.at(-1)).toBe('project=client:7');
});

it('the problem filter stays on after choosing another client', async () => {
    mock.url = '/topology';
    const { rerender } = render(<Index />);
    await waitFor(() => screen.getByTestId('map'));
    fireEvent.click(screen.getByText('Hanya bermasalah'));
    await waitFor(() => expect(mock.queries.at(-1)).toContain('problems=1'));
    expect(screen.getByText('Hanya bermasalah').getAttribute('aria-pressed')).toBe('true');
    mock.scope = { entity_type: 'client', id: 7, label: 'Klien lain' };
    rerender(<Index />);
    await waitFor(() => screen.getByText('Hanya bermasalah'));
    expect(screen.getByText('Hanya bermasalah').getAttribute('aria-pressed')).toBe('true');
    await waitFor(() => expect(mock.queries.at(-1)).toContain('problems=1'));
});

it('Mermaid asks for the filtered map', async () => {
    const asked: string[] = [];
    vi.stubGlobal('fetch', async (path: string) => {
        asked.push(path);
        if (path.includes('mermaid')) {
            return new Response('graph');
        }

        return new Response(
            JSON.stringify({
                items: [
                    {
                        id: 'internet',
                        parentId: null,
                        group: false,
                        layer: 'internet',
                        title: 'Internet',
                        problem: false,
                        entityType: null,
                        entityId: null,
                    },
                ],
                edges: [],
                open: [],
                focus: null,
                subdomains: [{ id: 1, host: 'ada.example' }],
            }),
        );
    });
    HTMLAnchorElement.prototype.click = () => {};
    render(<Index />);
    await waitFor(() => screen.getByTestId('map'));
    fireEvent.click(screen.getByText('Hanya bermasalah'));
    await waitFor(() => expect(asked.some((path) => path.includes('problems=1'))).toBe(true));
    fireEvent.click(screen.getByText('Mermaid'));
    await waitFor(() =>
        expect(asked.some((path) => path.includes('mermaid') && path.includes('problems=1'))).toBe(true),
    );
});
