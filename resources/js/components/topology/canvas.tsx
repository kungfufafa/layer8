import '@xyflow/react/dist/base.css';
import { Controls, MiniMap, type NodeTypes, ReactFlow, useReactFlow } from '@xyflow/react';
import { type CSSProperties, useEffect, useMemo } from 'react';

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

interface Props {
    view: TopologyView;
    layout: Layout;
    onToggle: (group: string) => void;
    onFocus: (item: TopologyItem) => void;
    onClear: () => void;
}

export function TopologyCanvas({ view, layout, onToggle, onFocus, onClear }: Props) {
    const { fitView } = useReactFlow();
    const { nodes, edges, focused } = useMemo(() => flowOf(view, layout), [view, layout]);

    useEffect(() => {
        void fitView({ nodes: focused, padding: '32px', minZoom: 0.65, maxZoom: 1.1, duration: 300 });
    }, [fitView, focused]);

    return (
        <FocusContext value={onFocus}>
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
        </FocusContext>
    );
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
