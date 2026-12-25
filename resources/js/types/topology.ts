import type { EntityType } from '@/types/inventory';

export type TopologyLayer =
    | 'internet'
    | 'dns'
    | 'edge'
    | 'ip'
    | 'nat'
    | 'proxy'
    | 'compute'
    | 'app'
    | 'data'
    | 'external';

export interface TopologyItem {
    id: string;
    parentId: string | null;
    group: boolean;
    layer: TopologyLayer;
    kind: string;
    title: string;
    subtitle: string;
    /** The Iconify name of its icon, such as `lucide:globe`. */
    icon: string;
    mono: boolean;
    /** How many instances of an app run, and on how many servers. */
    scale: string | null;
    count: number | null;
    problem: boolean;
    project: string;
    entityType: EntityType | null;
    entityId: number | null;
}

export interface TopologyEdge {
    id: string;
    source: string;
    target: string;
    label: string;
    kind: 'request' | 'dependency';
    problem: boolean;
}

/** The part of the map that is visible. */
export interface TopologyView {
    items: TopologyItem[];
    edges: TopologyEdge[];
    open: string[];
    /** The items in focus, or null while nothing is. */
    focus: string[] | null;
    subdomains: { id: number; host: string }[];
}
