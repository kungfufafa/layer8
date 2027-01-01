import { render } from '@testing-library/react';
import { getViewportForBounds } from '@xyflow/react';
import { expect, it, vi } from 'vite-plus/test';

import { TopologyCanvas } from '@/components/topology/canvas';
import { arrange } from '@/lib/topology-layout';
import type { TopologyItem, TopologyView } from '@/types/topology';

const fitView = vi.hoisted(() => vi.fn());
const setViewport = vi.hoisted(() => vi.fn());

vi.mock('@xyflow/react', async (importOriginal) => ({
    ...(await importOriginal<object>()),
    useReactFlow: () => ({ fitView, setViewport }),
    ReactFlow: ({ children }: { children?: React.ReactNode }) => <div>{children}</div>,
    Controls: () => null,
    MiniMap: () => null,
}));

const item = (id: string, layer: TopologyItem['layer'], extra: Partial<TopologyItem> = {}): TopologyItem => ({
    id,
    parentId: null,
    group: false,
    layer,
    kind: 'x',
    title: id,
    subtitle: '',
    icon: '',
    mono: false,
    scale: null,
    count: null,
    problem: false,
    project: '—',
    entityType: null,
    entityId: null,
    ...extra,
});

const line = (source: string, target: string) => ({
    id: `${source}->${target}`,
    source,
    target,
    label: '',
    kind: 'request' as const,
    problem: false,
});

function mapOf(servers: number, open: string[] = []): TopologyView {
    const items = [item('internet', 'internet'), item('group-dns', 'dns', { group: true })];
    const edges = [line('internet', 'group-dns')];

    for (let n = 0; n < servers; n += 1) {
        items.push(item(`ip-${n}`, 'ip'), item(`host-${n}`, 'compute', { group: true }));
        edges.push(line('group-dns', `ip-${n}`), line(`ip-${n}`, `host-${n}`));
    }

    return { items, edges, open, focus: null, subdomains: [] };
}

function paneSize() {
    Object.defineProperty(HTMLElement.prototype, 'clientWidth', { configurable: true, get: () => 1180 });
    Object.defineProperty(HTMLElement.prototype, 'clientHeight', { configurable: true, get: () => 620 });
}

it('keeps Internet readable on the first drawing of a wide map', async () => {
    paneSize();
    fitView.mockClear();
    setViewport.mockClear();
    const view = mapOf(20);
    const layout = await arrange(view);
    const frames = layout.placed.map(({ onMap }) => onMap);
    const x = Math.min(...frames.map((frame) => frame.x));
    const y = Math.min(...frames.map((frame) => frame.y));
    const bounds = {
        x,
        y,
        width: Math.max(...frames.map((frame) => frame.x + frame.width)) - x,
        height: Math.max(...frames.map((frame) => frame.y + frame.height)) - y,
    };
    const natural = getViewportForBounds(bounds, 1180, 620, 0.15, 1.1, '32px');
    expect(natural.zoom).toBeLessThan(0.65);

    render(<TopologyCanvas view={view} layout={layout} onToggle={() => {}} onFocus={() => {}} onClear={() => {}} />);

    expect(setViewport).toHaveBeenCalledTimes(1);
    const viewport = setViewport.mock.calls[0]?.[0] as { zoom: number; x: number; y: number };
    expect(viewport.zoom).toBe(0.65);
    const internet = layout.placed.find(({ item }) => item.id === 'internet')!.onMap;
    const left = internet.x * viewport.zoom + viewport.x;
    const top = internet.y * viewport.zoom + viewport.y;
    expect(left).toBeGreaterThanOrEqual(0);
    expect(left).toBeLessThan(1180);
    expect(top).toBeGreaterThanOrEqual(0);
    expect(top).toBeLessThan(620);
});

it('does not refit when items, open groups, and focus are unchanged', async () => {
    paneSize();
    fitView.mockClear();
    setViewport.mockClear();
    const view = mapOf(20);
    const layout = await arrange(view);
    const noop = () => {};
    const { rerender } = render(
        <TopologyCanvas view={view} layout={layout} onToggle={noop} onFocus={noop} onClear={noop} />,
    );
    expect(setViewport).toHaveBeenCalledTimes(1);

    rerender(
        <TopologyCanvas view={{ ...view }} layout={{ ...layout }} onToggle={noop} onFocus={noop} onClear={noop} />,
    );

    expect(setViewport).toHaveBeenCalledTimes(1);
    expect(fitView).not.toHaveBeenCalled();
});

it('restores readable zoom when returning from an empty or filtered map to a closed wide map', async () => {
    paneSize();
    fitView.mockClear();
    setViewport.mockClear();
    const empty: TopologyView = { items: [], edges: [], open: [], focus: null, subdomains: [] };
    const wide = mapOf(20);
    const wideLayout = await arrange(wide);
    const noop = () => {};
    const { rerender } = render(
        <TopologyCanvas
            view={empty}
            layout={{ placed: [], routes: new Map() }}
            onToggle={noop}
            onFocus={noop}
            onClear={noop}
        />,
    );
    rerender(<TopologyCanvas view={wide} layout={wideLayout} onToggle={noop} onFocus={noop} onClear={noop} />);

    expect(setViewport).toHaveBeenCalledTimes(1);
    const viewport = setViewport.mock.calls[0]?.[0] as { zoom: number } | undefined;
    expect(viewport?.zoom).toBe(0.65);
});

it('fits a group that was just opened, even among twenty servers', async () => {
    paneSize();
    const closed = mapOf(20);
    const opened = mapOf(20, ['host-19']);
    const closedLayout = await arrange(closed);
    const openedLayout = await arrange(opened);
    const noop = () => {};
    const { rerender } = render(
        <TopologyCanvas view={closed} layout={closedLayout} onToggle={noop} onFocus={noop} onClear={noop} />,
    );

    fitView.mockClear();
    setViewport.mockClear();
    rerender(<TopologyCanvas view={opened} layout={openedLayout} onToggle={noop} onFocus={noop} onClear={noop} />);

    expect(fitView).toHaveBeenCalledWith(
        expect.objectContaining({ nodes: [{ id: 'host-19' }], padding: '48px', maxZoom: 1.0 }),
    );
});

it('does not force a zoom floor on every later fit', async () => {
    paneSize();
    fitView.mockClear();
    setViewport.mockClear();
    const view = (open: string[]) => mapOf(2, open);
    const closedLayout = await arrange(view([]));
    const openedLayout = await arrange(view(['group-dns']));
    const noop = () => {};
    const { rerender } = render(
        <TopologyCanvas view={view([])} layout={closedLayout} onToggle={noop} onFocus={noop} onClear={noop} />,
    );
    rerender(
        <TopologyCanvas
            view={view(['group-dns'])}
            layout={openedLayout}
            onToggle={noop}
            onFocus={noop}
            onClear={noop}
        />,
    );

    expect(fitView.mock.calls.every((call) => call[0]?.minZoom === undefined)).toBe(true);
});
