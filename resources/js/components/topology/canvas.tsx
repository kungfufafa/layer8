import '@xyflow/react/dist/base.css';
import {
    BaseEdge,
    Controls,
    type Edge,
    type EdgeProps,
    type EdgeTypes,
    MarkerType,
    MiniMap,
    type NodeTypes,
    ReactFlow,
    useReactFlow,
} from '@xyflow/react';
import { type CSSProperties, useEffect, useMemo } from 'react';

import { GroupNode, ItemNode, type TopologyNode } from '@/components/topology/nodes';
import type { Layout, Route } from '@/lib/topology-layout';
import type { TopologyEdge, TopologyItem, TopologyView } from '@/types/topology';

type RoutedEdge = Edge<{ route: Route }, 'routed'>;

const nodeTypes: NodeTypes = { item: ItemNode, box: GroupNode };
const edgeTypes: EdgeTypes = { routed: RoutedLine };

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
        void fitView({ nodes: focused, padding: '32px', maxZoom: 1.1, duration: 300 });
    }, [fitView, focused]);

    return (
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
    );
}

function RoutedLine({
    data,
    label,
    labelStyle,
    labelBgStyle,
    labelBgPadding,
    labelBgBorderRadius,
    style,
    markerEnd,
}: EdgeProps<RoutedEdge>) {
    const { points = [], label: at } = data?.route ?? {};

    return (
        <BaseEdge
            path={points.map(({ x, y }, index) => `${index === 0 ? 'M' : 'L'}${x} ${y}`).join('')}
            label={label}
            labelX={at?.x}
            labelY={at?.y}
            {...{ labelStyle, labelBgStyle, labelBgPadding, labelBgBorderRadius, style, markerEnd }}
        />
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
    const edges = view.edges.map((edge): Edge => {
        const route = routes.get(edge.id);
        const isFocused = focus !== null && focus.has(edge.source) && focus.has(edge.target);
        const line = edgeOf(edge, focus && (isFocused ? 'focused' : 'dimmed'));

        if (!route) {
            return line;
        }

        // Many lines run side by side between the items of a grid, which leaves no room for their texts...
        const isCrowded = route.isShared && !isFocused && !edge.problem;

        return { ...line, type: 'routed', data: { route }, label: isCrowded ? undefined : line.label };
    });
    const focused = nodes.filter(({ data }) => !data.isDimmed).map(({ id }) => ({ id }));

    return { nodes, edges, focused };
}

function edgeOf({ id, source, target, label, kind, problem }: TopologyEdge, state: 'focused' | 'dimmed' | null): Edge {
    const color = problem ? 'var(--destructive)' : state === 'focused' ? 'var(--primary)' : 'var(--muted-foreground)';
    const width = state ? { focused: 1.75, dimmed: 0.75 }[state] : 1.25;
    const opacity = state === 'dimmed' ? 0.28 : 1;

    return {
        id,
        source,
        target,
        type: 'step',
        label: label || (problem ? '!' : undefined),
        style: {
            stroke: color,
            strokeWidth: width,
            strokeDasharray: kind === 'dependency' ? '4 3' : undefined,
            opacity,
        },
        markerEnd: kind === 'request' ? { type: MarkerType.ArrowClosed, color, width: 14, height: 14 } : undefined,
        labelStyle: {
            fill: problem ? 'var(--tag-red-foreground)' : 'var(--foreground-secondary)',
            fontSize: 10,
            opacity,
        },
        labelBgStyle: { fill: 'var(--background)', opacity },
        labelBgPadding: [4, 2],
        labelBgBorderRadius: 3,
    };
}
