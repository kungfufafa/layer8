import type { ElkExtendedEdge, ElkNode, LayoutOptions } from 'elkjs/lib/elk-api';

import { layerKeys } from '@/lib/topology';
import type { TopologyEdge, TopologyItem, TopologyView } from '@/types/topology';

interface Point {
    x: number;
    y: number;
}

interface Size {
    width: number;
    height: number;
}

/** An item with its place inside its group, and on the map as a whole. */
export interface Placed extends Point, Size {
    item: TopologyItem;
    isOpen: boolean;
    onMap: Point;
}

/** The way a line takes around everything that isn't on it. */
export interface Route {
    points: Point[];
    label: Point;
    /** Whether part of the way is the same for other lines, because it leads to an item in a grid. */
    isShared: boolean;
}

export interface Layout {
    placed: Placed[];
    routes: Map<string, Route>;
}

const padding = { side: 28, top: 48 };
const gap = 12;

/** Groups with more items than this are packed in a grid, unless there are other groups inside. */
const maxStacked = 4;

const label = { characterWidth: 6.2, height: 16 };

const layoutOptions: LayoutOptions = {
    'elk.algorithm': 'layered',
    'elk.direction': 'RIGHT',
    'elk.hierarchyHandling': 'INCLUDE_CHILDREN',
    'elk.partitioning.activate': 'true',
    'elk.spacing.nodeNode': '24',
    'elk.layered.spacing.nodeNodeBetweenLayers': '56',
    'elk.layered.considerModelOrder.strategy': 'NODES_AND_EDGES',
    'elk.edgeLabels.placement': 'CENTER',
    'elk.json.edgeCoords': 'ROOT',
};

const groupOptions: LayoutOptions = {
    'elk.padding': `[top=${padding.top},left=${padding.side},bottom=${padding.side},right=${padding.side}]`,
};

function sizeOf(item: TopologyItem): Size {
    if (item.group) {
        return { width: 176, height: 68 };
    }

    return item.layer === 'dns' ? { width: 176, height: 78 } : { width: 148, height: 82 };
}

function columnsFor(count: number) {
    if (count > 12) {
        return 4;
    }

    return count > 6 ? 3 : 2;
}

/** Places the visible items from left to right, with the items of open groups inside them. */
export async function arrange({ items, edges, open }: TopologyView): Promise<Layout> {
    const childrenOf = new Map<string | null, TopologyItem[]>();
    items.forEach((item) => childrenOf.set(item.parentId, [...(childrenOf.get(item.parentId) ?? []), item]));

    const boxes = new Map<string, Point & Size>();
    /** The group that an item is packed in, which the layout knows nothing of. */
    const gridOf = new Map<string, string>();

    const pack = (group: TopologyItem, children: TopologyItem[]): Size => {
        const columns = columnsFor(children.length);
        const width = Math.max(...children.map((child) => sizeOf(child).width));
        const height = Math.max(...children.map((child) => sizeOf(child).height));

        children.forEach((child, index) => {
            gridOf.set(child.id, group.id);
            boxes.set(child.id, {
                x: padding.side + (index % columns) * (width + gap),
                y: padding.top + Math.floor(index / columns) * (height + gap),
                ...sizeOf(child),
            });
        });

        return {
            width: padding.side * 2 + columns * (width + gap) - gap,
            height: padding.top + padding.side + Math.ceil(children.length / columns) * (height + gap) - gap,
        };
    };

    const nodeFor = (item: TopologyItem): ElkNode => {
        const children = childrenOf.get(item.id) ?? [];

        if (children.length > maxStacked && children.every((child) => !child.group)) {
            return { id: item.id, ...pack(item, children) };
        }

        return children.length > 0
            ? { id: item.id, children: children.map(nodeFor), layoutOptions: groupOptions }
            : { id: item.id, ...sizeOf(item) };
    };

    const children = (childrenOf.get(null) ?? []).map(nodeFor).map((node, index) => ({
        ...node,
        layoutOptions: {
            ...node.layoutOptions,
            'elk.partitioning.partition': String(layerKeys.indexOf(childrenOf.get(null)![index].layer)),
        },
    }));

    const { default: Elk } = await import('elkjs/lib/elk.bundled.js');
    const layout = await new Elk().layout({ id: 'map', layoutOptions, children, edges: linesFor(edges, gridOf) });

    const collect = (nodes: ElkNode[] = []) =>
        nodes.forEach(({ id, x = 0, y = 0, width = 0, height = 0, children: inside }) => {
            boxes.set(id, { x, y, width, height });
            collect(inside);
        });

    collect(layout.children);

    // Groups come before what is inside them, which is how they are drawn...
    const inOrder = (parent: string | null, origin: Point): Placed[] =>
        (childrenOf.get(parent) ?? []).flatMap((item) => {
            const box = boxes.get(item.id) ?? { x: 0, y: 0, ...sizeOf(item) };
            const onMap = { x: origin.x + box.x, y: origin.y + box.y };

            return [{ item, isOpen: item.group && open.includes(item.id), onMap, ...box }, ...inOrder(item.id, onMap)];
        });
    const placed = inOrder(null, { x: 0, y: 0 });

    return { placed, routes: routesFor(edges, gridOf, layout.edges ?? [], placed) };
}

/** The lines between what is laid out. All lines to the items of a grid from the same place are one. */
function linesFor(edges: TopologyEdge[], gridOf: Map<string, string>): ElkExtendedEdge[] {
    const lines = new Map<string, ElkExtendedEdge>();

    edges.forEach((edge) => {
        const id = lineOf(edge, gridOf);
        const source = gridOf.get(edge.source) ?? edge.source;
        const target = gridOf.get(edge.target) ?? edge.target;

        if (source !== target) {
            lines.set(id, {
                id,
                sources: [source],
                targets: [target],
                labels: edge.label
                    ? [{ text: edge.label, width: edge.label.length * label.characterWidth, height: label.height }]
                    : [],
            });
        }
    });

    return [...lines.values()];
}

function lineOf({ id, source, target }: TopologyEdge, gridOf: Map<string, string>) {
    return gridOf.has(source) || gridOf.has(target)
        ? `${gridOf.get(source) ?? source}->${gridOf.get(target) ?? target}`
        : id;
}

function routesFor(edges: TopologyEdge[], gridOf: Map<string, string>, lines: ElkExtendedEdge[], placed: Placed[]) {
    const linesById = new Map(lines.map((line) => [line.id, line]));
    const places = new Map(placed.map((place) => [place.item.id, place]));
    const routes = new Map<string, Route>();

    edges.forEach((edge) => {
        const line = linesById.get(lineOf(edge, gridOf));
        const section = line?.sections?.[0];
        const source = places.get(edge.source);
        const target = places.get(edge.target);

        if (!source || !target) {
            return;
        }

        const sourceGrid = places.get(gridOf.get(edge.source) ?? '');
        const targetGrid = places.get(gridOf.get(edge.target) ?? '');
        let points: Point[] = [];

        if (section) {
            points = [
                ...(sourceGrid ? wayOut(source, sourceGrid, section.startPoint) : []),
                section.startPoint,
                ...(section.bendPoints ?? []),
                section.endPoint,
                ...(targetGrid ? wayIn(target, targetGrid, section.endPoint) : []),
            ];
        } else if (sourceGrid && sourceGrid === targetGrid) {
            points = wayAcross(source, target);
        }

        if (points.length > 0) {
            const text = line?.labels?.[0];

            routes.set(edge.id, {
                points,
                isShared: gridOf.has(edge.source) || gridOf.has(edge.target),
                label: text
                    ? { x: (text.x ?? 0) + (text.width ?? 0) / 2, y: (text.y ?? 0) + (text.height ?? 0) / 2 }
                    : points[Math.floor(points.length / 2)],
            });
        }
    });

    return routes;
}

const middleOf = ({ onMap, height }: Placed) => onMap.y + height / 2;
const rightOf = ({ onMap, width }: Placed) => onMap.x + width;

// Lines run between the items of a grid rather than behind them. Those that leave an item keep to its
// own side, so that they don't seem to go on to the item next to it...
const lane = gap / 3;

function wayOut(item: Placed, grid: Placed, exit: Point): Point[] {
    const margin = rightOf(grid) - padding.side / 2;
    const beside = rightOf(item) + lane;
    const below = item.onMap.y + item.height + lane;
    const isLast = beside > rightOf(grid) - padding.side;

    return [
        { x: rightOf(item), y: middleOf(item) },
        ...(isLast
            ? [{ x: margin, y: middleOf(item) }]
            : [
                  { x: beside, y: middleOf(item) },
                  { x: beside, y: below },
                  { x: margin, y: below },
              ]),
        { x: margin, y: exit.y },
    ];
}

function wayIn(item: Placed, grid: Placed, entrance: Point): Point[] {
    const margin = grid.onMap.x + padding.side / 2;
    const isFirst = item.x === padding.side;

    return [
        { x: margin, y: entrance.y },
        ...(isFirst ? [{ x: margin, y: middleOf(item) }] : wayInFrom(margin, item)),
        { x: item.onMap.x, y: middleOf(item) },
    ];
}

function wayAcross(source: Placed, target: Placed): Point[] {
    const beside = rightOf(source) + lane;

    return [
        { x: rightOf(source), y: middleOf(source) },
        { x: beside, y: middleOf(source) },
        ...wayInFrom(beside, target),
        { x: target.onMap.x, y: middleOf(target) },
    ];
}

function wayInFrom(x: number, { onMap, height }: Placed): Point[] {
    const [beside, above] = [onMap.x - lane, onMap.y - lane];

    return [
        { x, y: above },
        { x: beside, y: above },
        { x: beside, y: onMap.y + height / 2 },
    ];
}
