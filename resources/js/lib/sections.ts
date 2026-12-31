import { entities } from '@/lib/entities';
import type { EntityType } from '@/types/inventory';

/** The tints that sections and clients may take. Red and orange stay out, because they mean a problem. */
export type Hue = 'blue' | 'purple' | 'pink' | 'turquoise' | 'sky' | 'yellow' | 'green';

/** Whole class names, because Tailwind only finds the classes that are written out. */
export const hues = {
    blue: {
        text: 'text-tag-blue-foreground',
        tile: 'bg-tag-blue text-tag-blue-foreground',
        current: 'aria-[current]:bg-tag-blue aria-[current]:text-tag-blue-foreground',
    },
    purple: {
        text: 'text-tag-purple-foreground',
        tile: 'bg-tag-purple text-tag-purple-foreground',
        current: 'aria-[current]:bg-tag-purple aria-[current]:text-tag-purple-foreground',
    },
    pink: {
        text: 'text-tag-pink-foreground',
        tile: 'bg-tag-pink text-tag-pink-foreground',
        current: 'aria-[current]:bg-tag-pink aria-[current]:text-tag-pink-foreground',
    },
    turquoise: {
        text: 'text-tag-turquoise-foreground',
        tile: 'bg-tag-turquoise text-tag-turquoise-foreground',
        current: 'aria-[current]:bg-tag-turquoise aria-[current]:text-tag-turquoise-foreground',
    },
    sky: {
        text: 'text-tag-sky-foreground',
        tile: 'bg-tag-sky text-tag-sky-foreground',
        current: 'aria-[current]:bg-tag-sky aria-[current]:text-tag-sky-foreground',
    },
    yellow: {
        text: 'text-tag-yellow-foreground',
        tile: 'bg-tag-yellow text-tag-yellow-foreground',
        current: 'aria-[current]:bg-tag-yellow aria-[current]:text-tag-yellow-foreground',
    },
    green: {
        text: 'text-tag-green-foreground',
        tile: 'bg-tag-green text-tag-green-foreground',
        current: 'aria-[current]:bg-tag-green aria-[current]:text-tag-green-foreground',
    },
} as const satisfies Record<Hue, { text: string; tile: string; current: string }>;

/** Where each kind of item belongs in the menu, and the tint that it is drawn with everywhere. */
export const sections = {
    domains: { label: 'Domain & email', hue: 'blue', types: ['domain', 'subdomain', 'dns_record'] },
    servers: { label: 'Server & jaringan', hue: 'purple', types: ['compute_node', 'ip', 'network', 'policy'] },
    proxies: { label: 'Proxy & firewall', hue: 'pink', types: ['hop', 'hop_listener', 'hop_rule', 'certificate'] },
    apps: {
        label: 'Aplikasi',
        hue: 'turquoise',
        types: ['app', 'deployment', 'workload', 'environment', 'external_service'],
    },
    data: { label: 'Database & backup', hue: 'sky', types: ['data_store', 'data_resource'] },
    clients: { label: 'Klien & project', hue: 'yellow', types: ['client', 'project', 'team', 'person'] },
    billing: { label: 'Langganan & biaya', hue: 'green', types: ['subscription', 'provider'] },
} as const satisfies Record<string, { label: string; hue: Hue; types: readonly EntityType[] }>;

export type SectionKey = keyof typeof sections;

export const sectionKeys = Object.keys(sections) as SectionKey[];

export const sectionOf = Object.fromEntries(
    sectionKeys.flatMap((key) => sections[key].types.map((type) => [type, key])),
) as Record<EntityType, SectionKey>;

export const hueOf = (type: EntityType) => hues[sections[sectionOf[type]].hue];

export const iconOfSection = (key: SectionKey) => entities[sections[key].types[0]].icon;

const clientHues: Hue[] = ['blue', 'purple', 'pink', 'turquoise', 'sky'];

/** The same name always gets the same tint. */
export function tintOf(name: string) {
    let sum = 0;

    for (let index = 0; index < name.length; index++) {
        sum += name.charCodeAt(index);
    }

    return hues[clientHues[sum % clientHues.length]];
}

/** One or two letters for a name: the first letter or digit of its first two words, such as “AB” for “A&B Contoh”. */
export function initialsOf(name: string) {
    const words = name.normalize('NFC').match(/[\p{L}\p{N}][\p{L}\p{M}\p{N}]*/gu) ?? [];
    const firsts = words.slice(0, 2).map((word) => String.fromCodePoint(word.codePointAt(0)!));

    return firsts.length > 0 ? firsts.join('').toLocaleUpperCase('id') : '?';
}
