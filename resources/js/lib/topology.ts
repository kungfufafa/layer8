import { type Hue, hues } from '@/lib/sections';
import type { TopologyItem, TopologyLayer } from '@/types/topology';

export const layers = {
    internet: 'Internet',
    dns: 'DNS',
    edge: 'CDN dan tunnel',
    ip: 'IP',
    nat: 'NAT',
    proxy: 'Proxy',
    compute: 'Compute',
    app: 'App',
    data: 'Data',
    external: 'Layanan luar',
} as const satisfies Record<TopologyLayer, string>;

export const layerKeys = Object.keys(layers) as TopologyLayer[];

/** Each layer in the tint of the section of the inventory that its items are in. What is outside stays grey. */
const layerHues: Record<TopologyLayer, Hue | null> = {
    internet: null,
    dns: 'blue',
    edge: 'pink',
    ip: 'purple',
    nat: 'pink',
    proxy: 'pink',
    compute: 'purple',
    app: 'turquoise',
    data: 'sky',
    external: null,
};

export const layerColorOf = (layer: TopologyLayer) => {
    const hue = layerHues[layer];

    return hue ? hues[hue].text : 'text-foreground-secondary';
};

/** The project of an item that belongs to none. */
export const noProject = '—';

export type TopologyFocus = { subdomain: number } | { node: TopologyItem };

/** What to show of the map. */
export interface TopologyRequest {
    scope: string | null;
    hidden: TopologyLayer[];
    open: string[];
    focus: TopologyFocus | null;
    /** Whether to open the groups on the way to the focus, and no others. */
    reveal: boolean;
    /** Whether to keep only the items and ways that a problem is on. */
    problemsOnly?: boolean;
}

export function queryOf({ scope, hidden, open, focus, reveal, problemsOnly }: TopologyRequest) {
    const query = new URLSearchParams();

    if (scope) {
        query.set('project', scope);
    }

    hidden.forEach((layer) => query.append('hidden[]', layer));
    open.forEach((group) => query.append('open[]', group));

    if (focus && 'subdomain' in focus) {
        query.set('subdomain', String(focus.subdomain));
    } else if (focus) {
        query.set('node', focus.node.id);
    }

    if (reveal) {
        query.set('reveal', '1');
    }

    if (problemsOnly) {
        query.set('problems', '1');
    }

    return query.toString();
}

export async function fetchTopology(path: string, signal?: AbortSignal) {
    // Without the header, the server takes this for a page and goes back to it after the next save...
    const response = await fetch(`/api/topology/${path}`, {
        headers: { Accept: 'application/json', 'X-Requested-With': 'XMLHttpRequest' },
        signal,
    });

    if (!response.ok) {
        throw new Error(`The map answered with ${response.status}.`);
    }

    return response;
}
