import { useEffect, useState } from 'react';
import { toast } from 'sonner';

import { queryOf, type TopologyFocus } from '@/lib/topology';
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
    const response = await fetch(`/api/topology/view?${query}`, { headers: { Accept: 'application/json' }, signal });

    if (!response.ok) {
        throw new Error(`The map answered with ${response.status}.`);
    }

    const view = (await response.json()) as TopologyView;

    return { view, layout: await arrange(view) };
}

/** The map of a client or project, with what is open and in focus. The last drawing stays until the next is ready. */
export function useTopology(scope: string | null, hidden: TopologyLayer[]) {
    const [selection, setSelection] = useState<Selection>({ open: [], focus: null, reveal: false, openBefore: null });
    const [drawing, setDrawing] = useState<Drawing | null>(null);
    const [hasFailed, setHasFailed] = useState(false);
    const [attempt, setAttempt] = useState(0);

    const query = queryOf({ scope, hidden, ...selection });

    useEffect(() => {
        const controller = new AbortController();

        draw(query, controller.signal)
            .then((next) => {
                if (!controller.signal.aborted) {
                    setDrawing(next);
                    setHasFailed(false);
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
        focus: selection.focus,
        retry: () => setAttempt(attempt + 1),
        toggle: (group: string) =>
            setSelection({
                ...selection,
                open: open.includes(group) ? open.filter((id) => id !== group) : [...open, group],
                reveal: false,
            }),
        focusSubdomain: (subdomain: number) =>
            setSelection({
                open,
                focus: { subdomain },
                reveal: true,
                openBefore: selection.openBefore ?? open,
            }),
        focusNode: (node: TopologyItem) => setSelection({ ...selection, open, focus: { node }, reveal: false }),
        clearFocus: () =>
            setSelection({ open: selection.openBefore ?? open, focus: null, reveal: false, openBefore: null }),
    };
}
