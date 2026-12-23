export type HopKind = 'dns' | 'cdn' | 'load_balancer' | 'ingress' | 'workload' | 'data';

export interface Hop {
    kind: HopKind;
    name: string;
    detail: string;
}

export interface Subdomain {
    id: number;
    name: string;
    environment: 'production' | 'staging';
    status: 'healthy' | 'degraded' | 'down';
    owner: string;
    checked_minutes_ago: number;
    hops: Hop[];
}
