import {
    IconAlertTriangle,
    IconCalendarDue,
    IconDatabaseExport,
    IconHeartbeat,
    IconHistory,
    IconRefresh,
    IconSettings,
    IconSitemap,
    IconTemplate,
    type Icon as TablerIcon,
} from '@tabler/icons-react';

import { entities } from '@/lib/entities';
import type { EntityType } from '@/types/inventory';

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
            { label: 'Masalah', href: '/problems', icon: IconAlertTriangle },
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

/** Links to an entity with its panel open. */
export function hrefOf({ entity_type, id }: { entity_type: EntityType; id: number }) {
    return `${entities[entity_type].path}?item=${id}`;
}
