import {
    IconAlertTriangle,
    IconBrandTelegram,
    IconCalendarDue,
    IconCloud,
    IconCloudUpload,
    IconDatabaseExport,
    IconHeartbeat,
    IconHistory,
    IconHome,
    IconMail,
    IconPlugConnected,
    IconRefresh,
    IconSettings,
    IconSitemap,
    IconSparkles,
    IconTemplate,
    IconTerminal2,
    IconTool,
    IconUsers,
    IconWand,
    type Icon as TablerIcon,
} from '@tabler/icons-react';

import { entities } from '@/lib/entities';
import type { EntityKey, EntityType } from '@/types/inventory';

export interface PageLink {
    label: string;
    href: string;
    icon: TablerIcon;
    /** Hidden from someone who sees only some clients, because it is about the whole installation. */
    isForEveryClient?: boolean;
}

const entityPages = (...types: EntityType[]): PageLink[] =>
    types.map((type) => ({ label: entities[type].label, href: entities[type].path, icon: entities[type].icon }));

/** What the sidebar links to. The first page opens, and the others are tabs next to it. */
export interface MenuItem {
    label: string;
    icon: TablerIcon;
    pages: PageLink[];
    /** Shown only to admins, because nobody else may use it. */
    isForAdmins?: boolean;
    isForEveryClient?: boolean;
}

const single = (label: string, href: string, icon: TablerIcon): MenuItem => ({
    label,
    icon,
    pages: [{ label, href, icon }],
});

export const menu: { label?: string; items: MenuItem[] }[] = [
    {
        items: [
            single('Beranda', '/', IconHome),
            {
                label: 'Masalah',
                icon: IconAlertTriangle,
                pages: [
                    { label: 'Masalah', href: '/problems', icon: IconAlertTriangle },
                    { label: 'Evaluasi AI', href: '/evaluations', icon: IconSparkles, isForEveryClient: true },
                ],
            },
            single('Status', '/monitors', IconHeartbeat),
            single('Pemeliharaan', '/maintenance-windows', IconTool),
            single('Topologi', '/topology', IconSitemap),
        ],
    },
    {
        label: 'Inventaris',
        items: [
            {
                label: 'Domain & email',
                icon: entities.domain.icon,
                pages: [
                    ...entityPages('domain', 'subdomain', 'dns_record'),
                    { label: 'Rapikan DNS', href: '/zone-checks', icon: IconWand },
                    { label: 'Email', href: '/mail-checks', icon: IconMail },
                ],
            },
            {
                label: 'Server & jaringan',
                icon: entities.compute_node.icon,
                pages: entityPages('compute_node', 'ip', 'network', 'policy'),
            },
            {
                label: 'Proxy & firewall',
                icon: entities.hop.icon,
                pages: entityPages('hop', 'hop_listener', 'hop_rule', 'certificate'),
            },
            {
                label: 'Aplikasi',
                icon: entities.app.icon,
                pages: [
                    ...entityPages('app', 'deployment', 'workload', 'environment', 'external_service'),
                    { label: 'Template', href: '/templates', icon: IconTemplate },
                ],
            },
            {
                label: 'Database & backup',
                icon: entities.data_store.icon,
                pages: [
                    ...entityPages('data_store', 'data_resource'),
                    { label: 'Backup', href: '/backups', icon: IconDatabaseExport },
                    { label: 'Penyimpanan', href: '/backup-destinations', icon: IconCloud },
                ],
            },
        ],
    },
    {
        label: 'Bisnis',
        items: [
            {
                label: 'Klien & project',
                icon: entities.client.icon,
                pages: entityPages('client', 'project', 'team', 'person'),
            },
            {
                label: 'Langganan & biaya',
                icon: entities.subscription.icon,
                pages: [
                    { label: 'Segera habis', href: '/renewals', icon: IconCalendarDue },
                    ...entityPages('subscription', 'provider'),
                ],
            },
        ],
    },
    {
        label: 'Sistem',
        items: [
            { ...single('Sinkronisasi', '/syncs', IconRefresh), isForEveryClient: true },
            single('Riwayat', '/changes', IconHistory),
            { ...single('Pengaturan', '/settings/edit', IconSettings), isForEveryClient: true },
            { ...single('Pengguna', '/users', IconUsers), isForAdmins: true },
        ],
    },
];

const items = menu.flatMap((group) => group.items);

export const pages = items.flatMap((item) => item.pages);

export const pathOf = (url: string) => url.split('?')[0];

export const queryOf = (url: string) => new URLSearchParams(url.split('?')[1]);

export const holds = (item: MenuItem, path: string) => item.pages.some(({ href }) => href === path);

/** The menu item that a page is under, with the pages next to it. */
export const menuItemOf = (path: string) => items.find((item) => holds(item, path));

/** What can be connected. Each link opens the form for it right away. */
export const connectLinks = {
    account: { label: 'Hubungkan akun', href: '/syncs?connect=account', icon: IconPlugConnected },
    server: { label: 'Hubungkan server lewat SSH', href: '/syncs?connect=server', icon: IconTerminal2 },
    telegram: { label: 'Tambah Telegram', href: '/monitors?connect=telegram', icon: IconBrandTelegram },
    storage: { label: 'Tambah penyimpanan', href: '/backup-destinations?connect=storage', icon: IconCloudUpload },
    backup: { label: 'Backup database', href: '/backups?connect=backup', icon: IconDatabaseExport },
    ai: { label: 'Hubungkan AI', href: '/evaluations?connect=ai', icon: IconSparkles },
} satisfies Record<string, PageLink>;

export type Connectable = keyof typeof connectLinks;

/** The name of the page that someone is on, and the entity whose panel is open there. */
export function whereIs(url: string): { page: string; item: EntityKey | null } {
    const path = pathOf(url);
    const id = Number(queryOf(url).get('item'));
    const type = (Object.keys(entities) as EntityType[]).find((type) => entities[type].path === path);

    return {
        page: pages.find(({ href }) => href === path)?.label ?? path,
        item: type && id ? { entity_type: type, id } : null,
    };
}

/** Links to the form for a new entity. */
export function addLinkOf(type: EntityType): PageLink {
    const { label, path, icon } = entities[type];

    return { label, href: `${path}?add`, icon };
}

/** Links to an entity with its panel open. */
export function hrefOf({ entity_type, id }: { entity_type: EntityType; id: number }) {
    return `${entities[entity_type].path}?item=${id}`;
}
