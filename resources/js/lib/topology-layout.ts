import type { ElkExtendedEdge, ElkNode, LayoutOptions } from 'elkjs/lib/elk-api';

import { layerKeys } from '@/lib/topology';
import { type Cell, type Frame, gap, padding, type Point, type Route, routesFor } from '@/lib/topology-routes';
import type { TopologyEdge, TopologyItem, TopologyView } from '@/types/topology';

/** An item with its place inside its group, and on the map as a whole. */
export interface Placed extends Frame {
    item: TopologyItem;
    isOpen: boolean;
    onMap: Frame;
}

export interface Layout {
    placed: Placed[];
    routes: Map<string, Route>;
}

type Size = Pick<Frame, 'width' | 'height'>;

/** What the layout has to work out, and where the items are that it knows nothing of. */
interface Plan {
    nodes: ElkNode[];
    lines: Map<string, ElkExtendedEdge>;
    /** Every packed item, inside the group that it's packed in. */
    boxes: Map<string, Frame>;
    cells: Map<string, Cell>;
    lineOf: (edge: TopologyEdge) => string;
}

/** Groups with more items than this are packed in rows, unless there are lines or other groups inside. */
const maxStacked = 4;

/** Groups with more lines inside for every item than this are packed too, because no layout untangles them. */
const maxLinesPerItem = 2;

/** From how many items on a group is always packed. The next one is for maps with too many lines. */
const packedFrom = [25, 5, 1];

/** The layout takes about 6 ms for every line. */
const maxLines = 100;

const aspectRatio = 1.6;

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

/** Places the visible items from left to right, with the items of open groups inside them. */
export async function arrange(view: TopologyView): Promise<Layout> {
    const childrenOf = groupByParent(view.items);
    const { nodes, lines, boxes, cells, lineOf } = planFor(view, childrenOf);

    const { default: Elk } = await import('elkjs/lib/elk.bundled.js');
    const layout = await new Elk().layout({ id: 'map', layoutOptions, children: nodes, edges: [...lines.values()] });

    const collect = (nodes: ElkNode[] = []) =>
        nodes.forEach(({ id, x = 0, y = 0, width = 0, height = 0, children }) => {
            boxes.set(id, { x, y, width, height });
            collect(children);
        });

    collect(layout.children);

    const frames = new Map(boxes);

    // Groups come before what is inside them, which is how they are drawn...
    const inOrder = (parent: string | null, origin: Point): Placed[] =>
        (childrenOf.get(parent) ?? []).flatMap((item) => {
            const box = boxes.get(item.id) ?? { x: 0, y: 0, ...sizeOf(item) };
            const rows = parent === null ? boxes.get(cells.get(item.id)?.grid ?? '') : undefined;
            const place = { ...box, x: box.x + (rows?.x ?? 0), y: box.y + (rows?.y ?? 0) };
            const onMap = { ...place, x: origin.x + place.x, y: origin.y + place.y };
            frames.set(item.id, onMap);

            return [
                { item, isOpen: item.group && view.open.includes(item.id), onMap, ...place },
                ...inOrder(item.id, onMap),
            ];
        });

    return {
        placed: inOrder(null, { x: 0, y: 0 }),
        routes: routesFor(view.edges, { frames, cells, lines: layout.edges ?? [], lineOf }),
    };
}

function sizeOf(item: TopologyItem): Size {
    if (item.group) {
        return { width: 176, height: 68 };
    }

    return item.layer === 'dns' ? { width: 176, height: 78 } : { width: 148, height: 82 };
}

type ByParent = Map<string | null, TopologyItem[]>;

function groupByParent(items: TopologyItem[]) {
    const childrenOf: ByParent = new Map();

    items.forEach((item) => {
        const siblings = childrenOf.get(item.parentId);

        if (siblings) {
            siblings.push(item);
        } else {
            childrenOf.set(item.parentId, [item]);
        }
    });

    return childrenOf;
}

function planFor(view: TopologyView, childrenOf: ByParent) {
    const linesInside = countLinesInside(view);
    let plan = planWith(packedFrom[0], view, childrenOf, linesInside);

    packedFrom.slice(1).forEach((count) => {
        if (plan.lines.size > maxLines) {
            plan = planWith(count, view, childrenOf, linesInside);
        }
    });

    return plan;
}

function planWith(
    count: number,
    { edges }: TopologyView,
    childrenOf: ByParent,
    linesInside: Map<string, number>,
): Plan {
    const boxes = new Map<string, Frame>();
    const cells = new Map<string, Cell>();

    /** Puts items next to each other in rows, and tells how much room they take. */
    const pack = (grid: string, children: TopologyItem[], top: number): Size => {
        const closed = children
            .filter(({ id }) => !childrenOf.has(id))
            .map((item) => ({ id: item.id, box: sizeOf(item) }));
        const open = children.flatMap(({ id }) => {
            const inside = childrenOf.get(id);

            return inside ? [{ id, box: pack(id, inside, padding.top) }] : [];
        });
        const cell = {
            width: Math.max(0, ...closed.map(({ box }) => box.width)),
            height: Math.max(0, ...closed.map(({ box }) => box.height)),
        };
        // Open groups come last, because they would leave gaps between the smaller items...
        const sized = [
            ...closed.map((item) => ({ ...item, ...cell })),
            ...open.map((item) => ({ ...item, ...item.box })),
        ];
        const isEven = open.length === 0;
        const rows = inRows(sized, isEven ? columnsFor(sized.length) * (cell.width + gap) : widthFor(sized));

        let y = top;

        rows.forEach((row) => {
            const height = Math.max(...row.map((item) => item.height));
            let x = padding.side;

            row.forEach(({ id, box, width }, index) => {
                boxes.set(id, { x, y, ...box });
                cells.set(id, {
                    grid,
                    isEven,
                    right: x + width,
                    top: y,
                    bottom: y + height,
                    isFirst: index === 0,
                    isLast: index === row.length - 1,
                });
                x += width + gap;
            });

            y += height + gap;
        });

        return { width: padding.side * 2 + Math.max(...rows.map(lengthOf)), height: y - gap + padding.side };
    };

    const nodeFor = (item: TopologyItem): ElkNode => {
        const children = childrenOf.get(item.id) ?? [];
        const lines = linesInside.get(item.id) ?? 0;
        const isPlain = lines === 0 && children.every((child) => !child.group);
        const isTangled = lines > children.length * maxLinesPerItem;

        if (children.length === 0) {
            return { id: item.id, ...sizeOf(item) };
        }

        return children.length >= count || (children.length > maxStacked && (isPlain || isTangled))
            ? { id: item.id, ...pack(item.id, children, padding.top) }
            : { id: item.id, children: children.map(nodeFor), layoutOptions: groupOptions };
    };

    const roots = childrenOf.get(null) ?? [];
    const nodes = layerKeys.flatMap((layer, index) => {
        const inLayer = roots.filter((item) => item.layer === layer);
        const loose = inLayer.filter(({ id }) => !childrenOf.has(id));
        const isCrowded = loose.length >= Math.max(count, maxStacked + 1);
        const grid = `loose-${layer}`;

        return [
            ...(isCrowded ? [{ id: grid, ...pack(grid, loose, gap) }] : []),
            ...inLayer.filter((item) => !isCrowded || !loose.includes(item)).map(nodeFor),
        ].map((node: ElkNode) => ({
            ...node,
            layoutOptions: { ...node.layoutOptions, 'elk.partitioning.partition': String(index) },
        }));
    });

    const outermost = (id: string): string => {
        const cell = cells.get(id);

        return cell ? outermost(cell.grid) : id;
    };
    // All lines to packed items from the same place are one...
    const isMerged = ({ source, target }: TopologyEdge) => count === 1 || cells.has(source) || cells.has(target);
    const lineOf = (edge: TopologyEdge) =>
        isMerged(edge) ? `${outermost(edge.source)}->${outermost(edge.target)}` : edge.id;
    const lines = new Map<string, ElkExtendedEdge>();

    edges.forEach((edge) => {
        const [source, target] = [outermost(edge.source), outermost(edge.target)];

        if (source !== target) {
            const id = lineOf(edge);
            const width = edge.label.length * label.characterWidth;
            const labels = edge.label && !isMerged(edge) ? [{ text: edge.label, width, height: label.height }] : [];
            lines.set(id, { id, sources: [source], targets: [target], labels });
        }
    });

    return { nodes, lines, boxes, cells, lineOf };
}

/** How many of the items in each group have a line between them. */
function countLinesInside({ items, edges }: TopologyView) {
    const parents = new Map(items.map(({ id, parentId }) => [id, parentId]));
    const around = (id: string | null | undefined): string[] => (id ? [id, ...around(parents.get(id))] : []);
    const pairs = new Map<string, Set<string>>();

    edges.forEach(({ source, target }) => {
        const [from, to] = [around(source), around(target)];
        const group = from.find((id, index) => index > 0 && to.indexOf(id) > 0);

        if (group) {
            const pair = `${from[from.indexOf(group) - 1]}->${to[to.indexOf(group) - 1]}`;
            pairs.set(group, (pairs.get(group) ?? new Set()).add(pair));
        }
    });

    return new Map([...pairs].map(([group, { size }]) => [group, size]));
}

function columnsFor(count: number) {
    if (count > 12) {
        return Math.max(4, Math.round(Math.sqrt(count)));
    }

    return count > 6 ? 3 : 2;
}

/** The width that makes a group of items of different sizes a bit wider than high. */
function widthFor(sizes: Size[]) {
    const area = sizes.reduce((sum, { width, height }) => sum + (width + gap) * (height + gap), 0);

    return Math.max(...sizes.map(({ width }) => width + gap), Math.sqrt(area * aspectRatio));
}

function inRows<Box extends Size>(boxes: Box[], width: number) {
    const rows: Box[][] = [[]];

    boxes.forEach((box) => {
        const row = rows[rows.length - 1];

        if (row.length > 0 && lengthOf(row) + gap + box.width > width) {
            rows.push([box]);
        } else {
            row.push(box);
        }
    });

    return rows;
}

const lengthOf = (row: Size[]) => row.reduce((sum, { width }) => sum + width + gap, -gap);
