import {
    IconBox,
    IconCloud,
    IconDatabase,
    IconLink,
    IconLoadBalancer,
    IconRoute,
    type Icon as TablerIcon,
} from '@tabler/icons-react';

import type { HopKind, Subdomain } from '@/types/subdomain';

export const hopKinds: Record<HopKind, { label: string; icon: TablerIcon }> = {
    dns: { label: 'DNS', icon: IconLink },
    cdn: { label: 'CDN', icon: IconCloud },
    load_balancer: { label: 'Load balancer', icon: IconLoadBalancer },
    ingress: { label: 'Ingress', icon: IconRoute },
    workload: { label: 'Workload', icon: IconBox },
    data: { label: 'Data', icon: IconDatabase },
};

export const statuses = {
    healthy: { label: 'Sehat', color: 'green' },
    degraded: { label: 'Lambat', color: 'orange' },
    down: { label: 'Mati', color: 'red' },
} as const;

export const environments = {
    production: { label: 'Production', color: 'purple' },
    staging: { label: 'Staging', color: 'sky' },
} as const;

export const views = {
    all: { label: 'Semua subdomain', href: '/subdomains', matches: () => true },
    production: {
        label: 'Production',
        href: '/subdomains?view=production',
        matches: (subdomain: Subdomain) => subdomain.environment === 'production',
    },
    staging: {
        label: 'Staging',
        href: '/subdomains?view=staging',
        matches: (subdomain: Subdomain) => subdomain.environment === 'staging',
    },
    issues: {
        label: 'Bermasalah',
        href: '/subdomains?view=issues',
        matches: (subdomain: Subdomain) => subdomain.status !== 'healthy',
    },
};

export type ViewKey = keyof typeof views;

export function viewFromUrl(url: string): ViewKey {
    const view = new URLSearchParams(url.split('?')[1]).get('view');

    return view !== null && Object.hasOwn(views, view) ? (view as ViewKey) : 'all';
}
