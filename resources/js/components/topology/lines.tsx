import { BaseEdge, type Edge, type EdgeProps, type EdgeTypes, MarkerType } from '@xyflow/react';

import type { Point, Route } from '@/lib/topology-routes';
import type { TopologyEdge, TopologyItem, TopologyView } from '@/types/topology';

type RoutedEdge = Edge<{ route: Route }, 'routed'>;
type BundledEdge = Edge<{ lines: string; arrows: string }, 'bundled'>;

export const edgeTypes: EdgeTypes = { routed: RoutedLine, bundled: BundledLines };

/** With more lines than this, those without a text are drawn together, so that the map still moves smoothly. */
const maxSeparate = 400;

export function edgesOf({ items, edges }: TopologyView, routes: Map<string, Route>, focus: Set<string> | null) {
    const isInFocus = ({ source, target }: TopologyEdge) => focus !== null && focus.has(source) && focus.has(target);
    const isNotable = (edge: TopologyEdge) => edge.problem || isInFocus(edge);
    const hasFewNotable = edges.filter(isNotable).length <= maxSeparate;
    const separate: Edge[] = [];
    const plain: RoutedEdge[] = [];

    edges.forEach((edge) => {
        const route = routes.get(edge.id);
        const line = edgeOf(edge, focus && (isInFocus(edge) ? 'focused' : 'dimmed'));

        if (!route) {
            separate.push(line);

            return;
        }

        // Many lines run side by side between the items of a grid, which leaves no room for their texts...
        const isCrowded = route.isShared && !(isNotable(edge) && hasFewNotable);
        const label = isCrowded ? undefined : line.label;

        (label || edges.length <= maxSeparate ? separate : plain).push({
            ...line,
            type: 'routed',
            data: { route },
            label,
        });
    });

    return [...bundlesOf(plain, items), ...separate];
}

/** One edge for all lines that look the same and run over the same groups. */
function bundlesOf(edges: RoutedEdge[], items: TopologyItem[]): BundledEdge[] {
    const parents = new Map(items.map(({ id, parentId }) => [id, parentId]));
    const depthOf = (id: string | null | undefined): number => (id ? 1 + depthOf(parents.get(id)) : 0);
    const bundles = new Map<string, RoutedEdge[]>();

    edges.forEach((edge) => {
        const depth = Math.max(depthOf(edge.source), depthOf(edge.target));
        const id = `${depth} ${JSON.stringify(edge.style)}`;
        const bundle = bundles.get(id);

        if (bundle) {
            bundle.push(edge);
        } else {
            bundles.set(id, [edge]);
        }
    });

    return [...bundles].map(([id, bundle]) => {
        const ways = bundle.map(({ data }) => data?.route.points ?? []);
        const [{ markerEnd, ...edge }] = bundle;

        return {
            ...edge,
            id,
            type: 'bundled',
            data: { lines: piecesOf(ways), arrows: markerEnd ? arrowsOf(ways) : '' },
        };
    });
}

const wayOf = (points: Point[]) => points.map(({ x, y }, index) => `${index === 0 ? 'M' : 'L'}${x} ${y}`).join('');

/** Every piece only once, because most of the way is the same for many lines. */
function piecesOf(ways: Point[][]) {
    const pieces = ways.flatMap((points) => points.slice(1).map((end, index) => wayOf([points[index], end])));

    return [...new Set(pieces)].join('');
}

/** Lines enter an item from the left, or from the right when they go back. */
function arrowsOf(ways: Point[][]) {
    const arrows = ways.map((points) => {
        const [before, end] = points.slice(-2);

        return `${wayOf([end])}l${before.x > end.x ? 5 : -5} -3.5v7z`;
    });

    return [...new Set(arrows)].join('');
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
            path={wayOf(points)}
            label={label}
            labelX={at?.x}
            labelY={at?.y}
            interactionWidth={0}
            {...{ labelStyle, labelBgStyle, labelBgPadding, labelBgBorderRadius, style, markerEnd }}
        />
    );
}

function BundledLines({ data, style }: EdgeProps<BundledEdge>) {
    return (
        <>
            <BaseEdge path={data?.lines ?? ''} interactionWidth={0} style={style} />
            <path d={data?.arrows} fill={style?.stroke} opacity={style?.opacity} />
        </>
    );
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
