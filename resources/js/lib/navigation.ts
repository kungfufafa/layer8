import {
    IconAlertTriangle,
    IconCalendarDue,
    IconDatabaseExport,
    IconHeartbeat,
    IconHistory,
    IconMail,
    IconRefresh,
    IconSettings,
    IconSitemap,
    IconSparkles,
    IconTemplate,
    IconWand,
    type Icon as TablerIcon,
} from '@tabler/icons-react';

import { entities } from '@/lib/entities';
import type { EntityKey, EntityType } from '@/types/inventory';

export interface PageLink {
    label: string;
    href: string;
    icon: TablerIcon;
}

const entityPages = (...types: EntityType[]): PageLink[] =>
    types.map((type) => ({ label: entities[type].label, href: entities[type].path, icon: entities[type].icon }));

export const pageGroups: { label: string; pages: PageLink[] }[] = [
    {
        label: 'Ringkasan',
        pages: [
            { label: 'Status', href: '/monitors', icon: IconHeartbeat },
            { label: 'Topologi', href: '/topology', icon: IconSitemap },
            { label: 'Email', href: '/mail-checks', icon: IconMail },
            { label: 'Rapikan DNS', href: '/zone-checks', icon: IconWand },
            { label: 'Masalah', href: '/problems', icon: IconAlertTriangle },
            { label: 'Evaluasi AI', href: '/evaluations', icon: IconSparkles },
            { label: 'Sinkronisasi', href: '/syncs', icon: IconRefresh },
            { label: 'Backup', href: '/backups', icon: IconDatabaseExport },
            { label: 'Segera habis', href: '/renewals', icon: IconCalendarDue },
            { label: 'Riwayat', href: '/changes', icon: IconHistory },
        ],
    },
    {
        label: 'Jaringan',
        pages: entityPages(
            'subdomain',
            'domain',
            'dns_record',
            'ip',
            'network',
            'hop',
            'hop_listener',
            'hop_rule',
            'certificate',
        ),
    },
    {
        label: 'Aplikasi',
        pages: [
            ...entityPages('app', 'deployment', 'workload', 'compute_node', 'environment'),
            { label: 'Template', href: '/templates', icon: IconTemplate },
        ],
    },
    { label: 'Data', pages: entityPages('data_store', 'data_resource', 'external_service', 'policy') },
    { label: 'Bisnis', pages: entityPages('client', 'project', 'provider', 'subscription') },
    { label: 'Orang', pages: entityPages('team', 'person') },
    { label: 'Sistem', pages: [{ label: 'Pengaturan', href: '/settings/edit', icon: IconSettings }] },
];

export const pages = pageGroups.flatMap((group) => group.pages);

/** The name of the page that someone is on, and the entity whose panel is open there. */
export function whereIs(url: string): { page: string; item: EntityKey | null } {
    const [path, query] = url.split('?');
    const id = Number(new URLSearchParams(query).get('item'));
    const type = (Object.keys(entities) as EntityType[]).find((type) => entities[type].path === path);

    return {
        page: pages.find(({ href }) => href === path)?.label ?? path,
        item: type && id ? { entity_type: type, id } : null,
    };
}

/** Links to an entity with its panel open. */
export function hrefOf({ entity_type, id }: { entity_type: EntityType; id: number }) {
    return `${entities[entity_type].path}?item=${id}`;
}
