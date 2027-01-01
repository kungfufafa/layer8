import { usePage } from '@inertiajs/react';
import {
    IconCalendar,
    IconCategory,
    IconCoin,
    IconCpu,
    IconFileText,
    IconHash,
    IconHeartbeat,
    IconLink,
    IconRoute,
    IconShieldCheck,
    IconToggleLeft,
    IconWorldWww,
    type Icon as TablerIcon,
} from '@tabler/icons-react';
import type { ReactNode } from 'react';

import { EntityChip, EntityChips, HiddenChip } from '@/components/inventory/entity-chip';
import { MonitorStatus } from '@/components/monitors/monitor-status';
import { Badge } from '@/components/ui/badge';
import { entities, type Field, type LinkField } from '@/lib/entities';
import { coverages, formatDate, formatMoney, formatSize, pathStatuses } from '@/lib/inventory';
import { isBlank, markOf, textOf, valueOf } from '@/lib/items';
import type { Cost, EntityKey, EntityType, Item, Kind, Specs } from '@/types/inventory';

export type Attribute = Field | LinkField;

const fieldIcons: Partial<Record<Field['type'], TablerIcon>> = {
    number: IconHash,
    date: IconCalendar,
    price: IconCoin,
    yes_no: IconToggleLeft,
    active: IconToggleLeft,
    url: IconLink,
    choice: IconCategory,
    kind: IconCategory,
    kinds: IconCategory,
    targets: IconShieldCheck,
};

export function iconOf(attribute: Attribute): TablerIcon {
    if ('rel' in attribute) {
        return entities[attribute.to[0]].icon;
    }

    return attribute.type === 'entity' ? entities[attribute.entity].icon : (fieldIcons[attribute.type] ?? IconFileText);
}

const noKinds: Kind[] = [];

export function useKinds(category: string) {
    const kinds = (usePage().props.kinds as Kind[] | undefined) ?? noKinds;

    return kinds.filter((kind) => kind.category === category);
}

export function KindName({ category, kind }: { category: string; kind: string }) {
    return useKinds(category).find((option) => option.kind === kind)?.label ?? kind;
}

export function Unknown({ children = 'Belum diketahui' }: { children?: ReactNode }) {
    return <span className="text-foreground-light">{children}</span>;
}

function linkedTo(item: Item, { rel }: LinkField): EntityKey[] {
    if (rel === 'belongs_to_project') {
        return item.projects.ids.map((id) => ({ entity_type: 'project', id }));
    }

    return item.links[rel] ?? [];
}

function FieldText({ field, item }: { field: Field; item: Item }) {
    const value = valueOf(item, field);

    switch (field.type) {
        case 'choice':
            return field.choices[textOf(value)] ?? value;
        case 'kind':
            return <KindName category={field.category} kind={textOf(value)} />;
        case 'kinds':
            return (
                <span className="flex flex-wrap gap-1">
                    {(value as string[]).map((kind) => (
                        <Badge key={kind}>
                            <KindName category={field.category} kind={kind} />
                        </Badge>
                    ))}
                </span>
            );
        case 'entity':
            return <EntityChip entity={{ entity_type: field.entity, id: Number(value) }} />;
        case 'targets':
            return <EntityChips entities={value as EntityKey[]} />;
        case 'date':
            return formatDate(textOf(value));
        case 'price':
            return formatMoney(textOf(value), item.values.currency as string | undefined);
        case 'yes_no':
            return value ? 'Ya' : 'Tidak';
        case 'active':
            return value ? 'Aktif' : <Badge variant="red">Tidak aktif</Badge>;
        case 'url':
            return (
                <a
                    href={textOf(value)}
                    target="_blank"
                    rel="noreferrer"
                    className="truncate underline underline-offset-2 hover:text-primary"
                    onClick={(event) => event.stopPropagation()}
                >
                    {textOf(value).replace(/^https?:\/\//, '')}
                </a>
            );
        default:
            return textOf(value);
    }
}

interface AttributeProps {
    item: Item;
    attribute: Attribute;
    /** How many links a table cell has room for. A panel shows them all, and a dash for what is blank. */
    limit?: number;
}

export function AttributeValue({ item, attribute, limit }: AttributeProps) {
    const isLink = 'rel' in attribute;
    const targets = isLink ? linkedTo(item, attribute) : [];
    const hidden = isLink ? (item.hidden_links?.[attribute.rel] ?? 0) : 0;

    if (targets.length > 0 || hidden > 0) {
        return (
            <span className="flex min-w-0 flex-wrap items-center gap-1">
                <EntityChips entities={targets} limit={limit} />
                {hidden > 0 && <HiddenChip count={hidden} />}
                {isLink && attribute.rel === 'belongs_to_project' && item.projects.inherited && !limit && (
                    <span className="text-xs text-foreground-light">dari induknya</span>
                )}
            </span>
        );
    }

    if (!isLink && !isBlank(valueOf(item, attribute))) {
        return <FieldText field={attribute} item={item} />;
    }

    if (item.not_applicable.includes(markOf(attribute))) {
        return <Unknown>Tidak berlaku</Unknown>;
    }

    if (attribute.tracked) {
        return <Unknown />;
    }

    return limit === undefined && '-';
}

export function CostText({ cost: { monthly, unpriced } }: { cost: Cost }) {
    const amounts = Object.entries(monthly).map(([currency, amount]) => formatMoney(amount, currency));

    if (unpriced.length === 0) {
        return amounts.length > 0 ? amounts.join(' + ') : <Unknown>Belum ada</Unknown>;
    }

    return (
        <>
            {amounts.map((amount) => `${amount} + `)}
            <Unknown>{unpriced.length} belum lengkap harganya</Unknown>
        </>
    );
}

/** The short version of what a server has, such as "2 core, 4 GB, 80 GB". */
export function summaryOf({ cpus, memory, disks }: Specs) {
    const disk = disks.reduce((total, { size }) => total + size, 0);

    return [cpus && `${cpus} core`, memory && formatSize(memory), disk && formatSize(disk)].filter(Boolean).join(' · ');
}

interface Column {
    id: string;
    label: string;
    icon: TablerIcon;
    render: (item: Item) => ReactNode;
    sortValue: (item: Item, findLabel: (key: EntityKey) => string | undefined) => string | number;
}

const monitorOrder: Record<string, number> = {
    down: 0,
    pending: 1,
    up: 2,
};

const pathOrder: Record<string, number> = {
    error: 0,
    incomplete: 1,
    no_dns: 2,
    complete: 3,
};

const factColumns: Record<string, Column> = {
    domain_id: {
        id: 'domain_id',
        label: 'Domain',
        icon: IconWorldWww,
        render: ({ values }) =>
            values.domain_id ? (
                <EntityChip entity={{ entity_type: 'domain', id: Number(values.domain_id) }} />
            ) : (
                <Unknown />
            ),
        sortValue: ({ values }, findLabel) =>
            values.domain_id ? (findLabel({ entity_type: 'domain', id: Number(values.domain_id) }) ?? '') : '',
    },
    monitor: {
        id: 'monitor',
        label: 'Kondisi',
        icon: IconHeartbeat,
        render: ({ facts }) =>
            facts?.monitor ? <MonitorStatus monitor={facts.monitor} /> : <Unknown>Belum dipantau</Unknown>,
        sortValue: ({ facts }) => (facts?.monitor ? (monitorOrder[facts.monitor.status] ?? 9) : 9),
    },
    path: {
        id: 'path',
        label: 'Jalur',
        icon: IconRoute,
        render: ({ facts }) =>
            facts?.trace && (
                <Badge variant={pathStatuses[facts.trace.status].color}>{pathStatuses[facts.trace.status].label}</Badge>
            ),
        sortValue: ({ facts }) => (facts?.trace ? (pathOrder[facts.trace.status] ?? 9) : 9),
    },
    specs: {
        id: 'specs',
        label: 'Spesifikasi',
        icon: IconCpu,
        render: ({ facts }) => facts?.specs && summaryOf(facts.specs),
        sortValue: ({ facts }) => (facts?.specs?.memory ?? 0) + (facts?.specs?.cpus ?? 0),
    },
    coverage: {
        id: 'coverage',
        label: 'Pembayaran',
        icon: IconCoin,
        render: ({ facts }) =>
            facts?.coverage && (
                <Badge variant={coverages[facts.coverage].color}>{coverages[facts.coverage].label}</Badge>
            ),
        sortValue: ({ facts }) => (facts?.coverage ? coverages[facts.coverage].label : ''),
    },
    cost: {
        id: 'cost',
        label: 'Biaya per bulan',
        icon: IconCoin,
        render: ({ facts }) => facts?.cost && <CostText cost={facts.cost} />,
        sortValue: ({ facts }) => Object.values(facts?.cost?.monthly ?? {}).reduce((sum, val) => sum + Number(val), 0),
    },
};

function sortValueOf(item: Item, attribute: Attribute, findLabel: (key: EntityKey) => string | undefined) {
    if ('rel' in attribute) {
        return linkedTo(item, attribute)
            .map((key) => findLabel(key) ?? '')
            .filter(Boolean)
            .join(', ');
    }

    const value = valueOf(item, attribute);

    if (isBlank(value)) {
        return attribute.type === 'number' || attribute.type === 'price' ? -1 : '';
    }

    switch (attribute.type) {
        case 'number':
        case 'price':
            return Number(value);
        case 'yes_no':
        case 'active':
            return value ? '1' : '0';
        case 'date':
            return textOf(value);
        case 'choice':
            return attribute.choices[textOf(value)] ?? textOf(value);
        case 'entity':
            return findLabel({ entity_type: attribute.entity, id: Number(value) }) ?? '';
        case 'targets':
            return (value as EntityKey[])
                .map((key) => findLabel(key) ?? '')
                .filter(Boolean)
                .join(', ');
        default:
            return textOf(value);
    }
}

export function columnsOf(type: EntityType): Column[] {
    const { columns, fields, links } = entities[type];

    return columns.map((name) => {
        if (name in factColumns) {
            return factColumns[name];
        }

        const attribute = fields.find((field) => field.name === name) ?? links.find((link) => link.rel === name)!;

        return {
            id: name,
            label: attribute.label,
            icon: iconOf(attribute),
            render: (item) => <AttributeValue item={item} attribute={attribute} limit={2} />,
            sortValue: (item, findLabel) => sortValueOf(item, attribute, findLabel),
        };
    });
}
