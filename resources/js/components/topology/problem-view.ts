import type { TopologyItem, TopologyView } from '@/types/topology';

function addAncestors(id: string, byId: Map<string, TopologyItem>, keep: Set<string>) {
    let parent = byId.get(id)?.parentId ?? null;

    while (parent) {
        keep.add(parent);
        parent = byId.get(parent)?.parentId ?? null;
    }
}

function walk(start: string[], nextOf: Map<string, string[]>, byId: Map<string, TopologyItem>, keep: Set<string>) {
    const queue = [...start];

    while (queue.length > 0) {
        const id = queue.pop()!;

        for (const next of nextOf.get(id) ?? []) {
            if (byId.has(next) && !keep.has(next)) {
                keep.add(next);
                queue.push(next);
            }
        }
    }
}

export function filterProblemView(view: TopologyView): TopologyView {
    const byId = new Map(view.items.map((item) => [item.id, item]));
    const keep = new Set<string>();

    for (const item of view.items) {
        if (item.problem) {
            keep.add(item.id);
        }
    }

    for (const edge of view.edges) {
        if (edge.problem) {
            keep.add(edge.source);
            keep.add(edge.target);
        }
    }

    const seeds = [...keep];
    const outgoing = new Map<string, string[]>();
    const incoming = new Map<string, string[]>();

    for (const edge of view.edges) {
        if (edge.kind !== 'request' && !edge.problem) {
            continue;
        }

        outgoing.set(edge.source, [...(outgoing.get(edge.source) ?? []), edge.target]);
        incoming.set(edge.target, [...(incoming.get(edge.target) ?? []), edge.source]);
    }

    walk(seeds, outgoing, byId, keep);
    walk(seeds, incoming, byId, keep);

    for (const id of keep) {
        addAncestors(id, byId, keep);
    }

    const items = view.items.filter((item) => keep.has(item.id));
    const edges = view.edges.filter((edge) => keep.has(edge.source) && keep.has(edge.target));
    const open = view.open.filter((id) => keep.has(id));
    const focused = view.focus?.filter((id) => keep.has(id)) ?? null;

    return {
        ...view,
        items,
        edges,
        open,
        focus: focused && focused.length > 0 ? focused : null,
    };
}
