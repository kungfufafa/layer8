import '@xyflow/react/dist/base.css';
import { Controls, getViewportForBounds, MiniMap, type NodeTypes, ReactFlow, useReactFlow } from '@xyflow/react';
import { type CSSProperties, useEffect, useMemo, useRef } from 'react';

import { edgesOf, edgeTypes } from '@/components/topology/lines';
import { FocusContext, GroupNode, ItemNode, type TopologyNode } from '@/components/topology/nodes';
import type { Layout } from '@/lib/topology-layout';
import type { TopologyItem, TopologyView } from '@/types/topology';

const nodeTypes: NodeTypes = { item: ItemNode, box: GroupNode };

const colors = {
    '--xy-controls-button-background-color': 'var(--background)',
    '--xy-controls-button-background-color-hover': 'var(--background-tertiary)',
    '--xy-controls-button-color': 'var(--foreground-secondary)',
    '--xy-controls-button-color-hover': 'var(--foreground)',
    '--xy-controls-button-border-color': 'var(--border)',
    '--xy-minimap-background-color': 'var(--background-secondary)',
    '--xy-minimap-mask-background-color': 'var(--accent-medium)',
    '--xy-attribution-background-color': 'transparent',
} as CSSProperties;

const texts = {
    'controls.ariaLabel': 'Atur tampilan peta',
    'controls.zoomIn.ariaLabel': 'Perbesar',
    'controls.zoomOut.ariaLabel': 'Perkecil',
    'controls.fitView.ariaLabel': 'Tampilkan semua',
    'minimap.ariaLabel': 'Peta kecil',
};

const readableZoom = 0.65;

interface Props {
    view: TopologyView;
    layout: Layout;
    onToggle: (group: string) => void;
    onFocus: (item: TopologyItem) => void;
    onClear: () => void;
}

export function TopologyCanvas({ view, layout, onToggle, onFocus, onClear }: Props) {
    const { fitView, setViewport } = useReactFlow();
    const pane = useRef<HTMLDivElement>(null);
    const previousOpen = useRef<string[] | null>(null);
    const lastFitSignature = useRef<string | null>(null);
    const { nodes, edges, focused } = useMemo(() => flowOf(view, layout), [view, layout]);

    useEffect(() => {
        const before = previousOpen.current;
        previousOpen.current = view.open;

        if (layout.placed.length === 0) {
            lastFitSignature.current = null;
            return;
        }

        const signature = `${view.items.map((item) => item.id).join(',')}::${view.open.join(',')}::${view.focus?.join(',') ?? ''}`;
        if (signature === lastFitSignature.current) {
            return;
        }
        lastFitSignature.current = signature;

        const opened = before === null ? undefined : view.open.find((id) => !before.includes(id));

        if (view.focus !== null) {
            void fitView({ nodes: focused, padding: '32px', maxZoom: 1.1, duration: 300 });
            return;
        }

        if (opened) {
            void fitView({ nodes: [{ id: opened }], padding: '48px', maxZoom: 1.0, duration: 300 });
            return;
        }

        if (view.open.length === 0) {
            fitInitial(layout, pane.current, fitView, setViewport);
            return;
        }

        void fitView({ nodes: focused, padding: '32px', maxZoom: 1.1, duration: 300 });
    }, [fitView, focused, layout, setViewport, view.focus, view.items, view.open]);

    return (
        <FocusContext value={onFocus}>
            <div ref={pane} className="h-full w-full">
                <ReactFlow<TopologyNode>
                    nodes={nodes}
                    edges={edges}
                    nodeTypes={nodeTypes}
                    edgeTypes={edgeTypes}
                    nodesDraggable={false}
                    nodesConnectable={false}
                    nodesFocusable={false}
                    edgesFocusable={false}
                    elementsSelectable={false}
                    zoomOnDoubleClick={false}
                    minZoom={0.15}
                    maxZoom={1.8}
                    ariaLabelConfig={texts}
                    style={colors}
                    onNodeClick={(_, { data: { item } }) => (item.group ? onToggle(item.id) : onFocus(item))}
                    onPaneClick={onClear}
                >
                    <Controls showInteractive={false} className="overflow-hidden rounded-md border" />
                    <MiniMap<TopologyNode>
                        pannable
                        zoomable
                        className="rounded-md border max-md:hidden"
                        nodeColor={({ data }) => (data.isOpen ? 'transparent' : 'var(--border-strong)')}
                        nodeStrokeColor="var(--border-strong)"
                    />
                </ReactFlow>
            </div>
        </FocusContext>
    );
}

function fitInitial(
    layout: Layout,
    pane: HTMLDivElement | null,
    fitView: ReturnType<typeof useReactFlow>['fitView'],
    setViewport: ReturnType<typeof useReactFlow>['setViewport'],
) {
    const bounds = boundsOf(layout);
    const width = pane?.clientWidth ?? 0;
    const height = pane?.clientHeight ?? 0;

    if (!bounds || width === 0 || height === 0) {
        void fitView({ padding: '32px', maxZoom: 1.1, duration: 300 });
        return;
    }

    const natural = getViewportForBounds(bounds, width, height, 0.15, 1.1, '32px');

    if (natural.zoom >= readableZoom) {
        void fitView({ padding: '32px', maxZoom: 1.1, duration: 300 });
        return;
    }

    const leftmost = layout.placed.filter(({ onMap }) => onMap.x === bounds.x);
    const top = Math.min(...leftmost.map(({ onMap }) => onMap.y));
    const bottom = Math.max(...leftmost.map(({ onMap }) => onMap.y + onMap.height));
    const zoom = readableZoom;

    void setViewport(
        {
            x: 32 - bounds.x * zoom,
            y: height / 2 - ((top + bottom) / 2) * zoom,
            zoom,
        },
        { duration: 300 },
    );
}

function boundsOf(layout: Layout) {
    if (layout.placed.length === 0) {
        return null;
    }

    const frames = layout.placed.map(({ onMap }) => onMap);
    const x = Math.min(...frames.map((frame) => frame.x));
    const y = Math.min(...frames.map((frame) => frame.y));

    return {
        x,
        y,
        width: Math.max(...frames.map((frame) => frame.x + frame.width)) - x,
        height: Math.max(...frames.map((frame) => frame.y + frame.height)) - y,
    };
}

function flowOf(view: TopologyView, { placed, routes }: Layout) {
    const focus = view.focus && new Set(view.focus);

    const nodes = placed.map(({ item, isOpen, x, y, width, height }): TopologyNode => ({
        id: item.id,
        type: item.group ? 'box' : 'item',
        position: { x, y },
        width,
        height,
        parentId: item.parentId ?? undefined,
        data: { item, isOpen, isDimmed: focus !== null && !focus.has(item.id) },
    }));
    const focused = nodes.filter(({ data }) => !data.isDimmed).map(({ id }) => ({ id }));

    return { nodes, edges: edgesOf(view, routes, focus), focused };
}
