import type { ElkExtendedEdge } from 'elkjs/lib/elk-api';

import type { TopologyEdge } from '@/types/topology';

export interface Point {
    x: number;
    y: number;
}

export interface Frame extends Point {
    width: number;
    height: number;
}

/** Where an item is packed, with the row that it's in. */
export interface Cell {
    grid: string;
    /** Whether all rows have the same columns, so that lines can run between them. */
    isEven: boolean;
    right: number;
    top: number;
    bottom: number;
    isFirst: boolean;
    isLast: boolean;
}

/** The way a line takes around everything that isn't on it. */
export interface Route {
    points: Point[];
    label: Point;
    /** Whether part of the way is the same for other lines. */
    isShared: boolean;
}

export const padding = { side: 28, top: 48 };
export const gap = 12;

// Lines run between packed items rather than behind them. Those that leave an item keep to its own side,
// so that they don't seem to go on to the item next to it...
const lane = gap / 3;

/** Where lines enter and leave an open group, next to its title. */
const door = padding.top / 2;

interface Places {
    /** Where everything is on the map. */
    frames: Map<string, Frame>;
    cells: Map<string, Cell>;
    /** The lines that were laid out, which stand for one or more lines of the map. */
    lines: ElkExtendedEdge[];
    lineOf: (edge: TopologyEdge) => string;
}

/** An item, or a group around it, in the grid that it's packed in. */
interface Level {
    box: Frame;
    grid: Frame;
    cell: Cell;
}

export function routesFor(edges: TopologyEdge[], { frames, cells, lines, lineOf }: Places) {
    const linesById = new Map(lines.map((line) => [line.id, line]));
    const routes = new Map<string, Route>();

    const levelsOf = (id: string): Level[] => {
        const cell = cells.get(id);
        const [box, grid] = [frames.get(id), frames.get(cell?.grid ?? '')];

        return cell && box && grid ? [{ box, grid, cell }, ...levelsOf(cell.grid)] : [];
    };

    edges.forEach((edge) => {
        const [start, end] = [frames.get(edge.source), frames.get(edge.target)];

        if (!start || !end) {
            return;
        }

        const [from, to] = [levelsOf(edge.source), levelsOf(edge.target)];
        const shared = from.findIndex(({ grid }) => to.some((level) => level.grid === grid));
        const line = linesById.get(lineOf(edge));
        const section = line?.sections?.[0];
        let points: Point[] = [];

        if (shared >= 0) {
            const inside = to.findIndex(({ grid }) => grid === from[shared].grid);
            points = wayAcross(from.slice(0, shared + 1), to.slice(0, inside + 1), middleOf(start));
        } else if (section) {
            points = [
                ...wayTo(start, from, section.startPoint).toReversed(),
                ...(section.bendPoints ?? []),
                ...wayTo(end, to, section.endPoint),
            ];
        }

        if (points.length > 0) {
            const text = line?.labels?.[0];

            routes.set(edge.id, {
                points,
                isShared: from.length > 0 || to.length > 0 || lineOf(edge) !== edge.id,
                label: text
                    ? { x: (text.x ?? 0) + (text.width ?? 0) / 2, y: (text.y ?? 0) + (text.height ?? 0) / 2 }
                    : middleOfLongest(points),
            });
        }
    });

    return routes;
}

const rightOf = ({ x, width }: Frame) => x + width;
const middleOf = ({ y, height }: Frame) => y + height / 2;

/** From the side of the outermost grid around an item to that item. Lines that go back come from the right. */
function wayTo(item: Frame, levels: Level[], from: Point): Point[] {
    const grid = levels.at(-1)?.grid;

    if (!grid) {
        return [from];
    }

    if (from.x < grid.x + grid.width / 2) {
        return [from, ...wayIn(levels, from.y)];
    }

    const margin = { x: rightOf(grid) - padding.side / 2, y: from.y };

    return [from, margin, ...wayOut(levels, middleOf(item)).toReversed()];
}

/** From an item to the right side of the outermost grid around it. */
function wayOut(levels: Level[], from: number): Point[] {
    let y = from;

    return levels.flatMap(({ box, grid, cell }) => {
        const [beside, margin] = [rightOf(box) + lane, rightOf(grid) - padding.side / 2];
        const start = { x: rightOf(box), y };

        if (cell.isLast) {
            return [start, { x: margin, y }];
        }

        const way = [start, { x: beside, y }];
        y = grid.y + cell.bottom + lane;

        return [...way, { x: beside, y }, { x: margin, y }];
    });
}

/** From the left side of the outermost grid around an item to that item. */
function wayIn(levels: Level[], from: number): Point[] {
    let y = from;

    return levels.toReversed().flatMap((level, index) => {
        const margin = level.grid.x + padding.side / 2;
        const start = { x: margin, y };
        y = entranceOf(level, index === levels.length - 1);

        return [
            start,
            ...(level.cell.isFirst ? [{ x: margin, y }] : wayBeside(margin, level, y)),
            { x: level.box.x, y },
        ];
    });
}

/** Between two items in the same grid. The last level of both is the one in that grid. */
function wayAcross(from: Level[], to: Level[], y: number): Point[] {
    const [source, target] = [from[from.length - 1], to[to.length - 1]];
    const out = wayOut(from.slice(0, -1), y);
    const start = { x: rightOf(source.box), y: out[out.length - 1]?.y ?? y };
    const beside = source.grid.x + source.cell.right + lane;
    const entrance = entranceOf(target, to.length === 1);
    const margin = rightOf(source.grid) - padding.side / 2;
    const below = source.grid.y + source.cell.bottom + lane;

    return [
        ...out,
        start,
        { x: beside, y: start.y },
        ...(source.cell.isEven
            ? wayBeside(beside, target, entrance)
            : [{ x: beside, y: below }, { x: margin, y: below }, ...wayBeside(margin, target, entrance)]),
        { x: target.box.x, y: entrance },
        ...wayIn(to.slice(0, -1), entrance),
    ];
}

/** Over the row of an item, and down on its left side. */
function wayBeside(x: number, { box, grid, cell }: Level, entrance: number): Point[] {
    const [beside, above] = [box.x - lane, grid.y + cell.top - lane];

    return [
        { x, y: above },
        { x: beside, y: above },
        { x: beside, y: entrance },
    ];
}

const entranceOf = ({ box }: Level, isItem: boolean) => (isItem ? middleOf(box) : box.y + door);

function middleOfLongest(points: Point[]): Point {
    const pieces = points.slice(1).map((end, index) => ({ start: points[index], end }));
    const lengthOf = ({ start, end }: (typeof pieces)[number]) => Math.abs(end.x - start.x);
    const { start, end } = pieces.reduce((longest, piece) => (lengthOf(piece) > lengthOf(longest) ? piece : longest));

    return { x: (start.x + end.x) / 2, y: (start.y + end.y) / 2 };
}
