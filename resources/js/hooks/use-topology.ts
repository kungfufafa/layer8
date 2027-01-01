import { useEffect, useState } from 'react';
import { toast } from 'sonner';

import { fetchTopology, queryOf, type TopologyFocus } from '@/lib/topology';
import { arrange, type Layout } from '@/lib/topology-layout';
import type { TopologyItem, TopologyLayer, TopologyView } from '@/types/topology';

interface Selection {
    open: string[];
    focus: TopologyFocus | null;
    reveal: boolean;
    /** The groups that were open before the focus opened others, to go back to. */
    openBefore: string[] | null;
}

interface Drawing {
    view: TopologyView;
    layout: Layout;
}

async function draw(query: string, signal: AbortSignal): Promise<Drawing> {
    const response = await fetchTopology(`view?${query}`, signal);
    const view = (await response.json()) as TopologyView;

    return { view, layout: await arrange(view) };
}

function stubNode(id: string): TopologyItem {
    return {
        id,
        parentId: null,
        group: false,
        layer: 'internet',
        kind: '',
        title: id,
        subtitle: '',
        icon: '',
        mono: false,
        scale: null,
        count: null,
        problem: false,
        project: '',
        entityType: null,
        entityId: null,
    };
}

export function focusOfUrl(url: string): TopologyFocus | null {
    const query = new URLSearchParams(url.split('?')[1] ?? '');
    const subdomain = query.get('subdomain');

    if (subdomain && /^\d+$/.test(subdomain)) {
        return { subdomain: Number(subdomain) };
    }

    const node = query.get('node');

    return node ? { node: stubNode(node) } : null;
}

function namedFocus(focus: TopologyFocus | null, view: TopologyView | undefined): TopologyFocus | null {
    if (!focus || !('node' in focus) || !view) {
        return focus;
    }

    const item = view.items.find(({ id }) => id === focus.node.id);

    return item && item !== focus.node ? { node: item } : focus;
}

/** The map of a client or project, with what is open and in focus. The last drawing stays until the next is ready. */
export function useTopology(
    scope: string | null,
    hidden: TopologyLayer[],
    initialFocus: TopologyFocus | null = null,
    problemsOnly = false,
) {
    const [selection, setSelection] = useState<Selection>({
        open: [],
        focus: initialFocus,
        reveal: initialFocus !== null,
        openBefore: initialFocus ? [] : null,
    });
    const [drawing, setDrawing] = useState<Drawing | null>(null);
    const [hasFailed, setHasFailed] = useState(false);
    const [attempt, setAttempt] = useState(0);

    const query = queryOf({ scope, hidden, problemsOnly, ...selection });

    useEffect(() => {
        const controller = new AbortController();

        draw(query, controller.signal)
            .then((next) => {
                if (!controller.signal.aborted) {
                    setDrawing(next);
                    setHasFailed(false);
                    setSelection((current) => {
                        if (current.focus !== null && next.view.focus === null) {
                            return { ...current, focus: null, reveal: false, openBefore: null };
                        }

                        const focus = namedFocus(current.focus, next.view);

                        return focus === current.focus ? current : { ...current, focus };
                    });
                }
            })
            .catch(() => {
                if (!controller.signal.aborted) {
                    setHasFailed(true);
                    toast.error('Peta gagal dimuat. Coba lagi.');
                }
            });

        return () => controller.abort();
    }, [query, attempt]);

    const open = (selection.reveal ? drawing?.view.open : null) ?? selection.open;

    return {
        drawing,
        hasFailed,
        query,
        focus: namedFocus(selection.focus, drawing?.view),
        retry: () => setAttempt(attempt + 1),
        toggle: (group: string) =>
            setSelection({
                ...selection,
                open: open.includes(group) ? open.filter((id) => id !== group) : [...open, group],
                reveal: false,
            }),
        focusOn: (focus: TopologyFocus) =>
            setSelection({
                open,
                focus,
                reveal: true,
                openBefore: selection.openBefore ?? open,
            }),
        clearFocus: () =>
            setSelection({ open: selection.openBefore ?? open, focus: null, reveal: false, openBefore: null }),
    };
}
