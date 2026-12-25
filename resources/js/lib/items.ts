import { entities, type Field, type LinkField } from '@/lib/entities';
import { lifecycleKeys, splitTags } from '@/lib/inventory';
import type { EntityKey, EntityType, Item, Lifecycle, LinkTarget, RelationType } from '@/types/inventory';

export type FormValue = string | boolean | number | null | string[] | EntityKey[];

export interface ItemData {
    values: Record<string, FormValue>;
    links: Partial<Record<RelationType, LinkTarget[]>>;
    lifecycle: Lifecycle;
    tags: string;
    notes: string;
    not_applicable: string[];
}

/** The name under which a field is marked as not applicable. */
export function markOf(attribute: Field | LinkField) {
    return 'rel' in attribute ? attribute.rel : attribute.name.split('.').at(-1)!;
}

function read(source: unknown, path: string[]) {
    return path.reduce<unknown>((value, key) => (value as Record<string, unknown> | null)?.[key], source);
}

export function valueOf(item: Item, field: Field): FormValue {
    if (field.type === 'targets') {
        return item.related.filter(({ via, outgoing }) => via === 'protects' && outgoing).map(({ entity }) => entity);
    }

    const path = (field.from ?? field.name).split('.');
    const value = read(path[0] in item.values ? item.values : item.facts, path);

    if (field.type === 'kinds') {
        return splitTags(typeof value === 'string' ? value : '');
    }

    return (value as FormValue | undefined) ?? null;
}

function blankValue(field: Field): FormValue {
    switch (field.type) {
        case 'kinds':
        case 'targets':
            return [];
        case 'entity':
        case 'yes_no':
            return null;
        case 'active':
            return true;
        default:
            return field.initial ?? '';
    }
}

function editableValue(field: Field, value: FormValue): FormValue {
    if (field.type === 'yes_no' || field.type === 'active' || field.type === 'entity' || typeof value === 'object') {
        return value ?? blankValue({ ...field, initial: undefined });
    }

    return String(value);
}

export function blankItem(type: EntityType): ItemData {
    return {
        values: Object.fromEntries(entities[type].fields.map((field) => [field.name, blankValue(field)])),
        links: {},
        lifecycle: 'active',
        tags: '',
        notes: '',
        not_applicable: [],
    };
}

export function editableItem(type: EntityType, item: Item): ItemData {
    return {
        values: Object.fromEntries(
            entities[type].fields.map((field) => [field.name, editableValue(field, valueOf(item, field))]),
        ),
        links: item.links,
        lifecycle: item.values.lifecycle,
        tags: item.values.tags,
        notes: item.values.notes,
        not_applicable: item.not_applicable,
    };
}

/** Fills a new item from a link such as `?add&hop_id=3&covers=domain:5`. */
export function prefilledItem(type: EntityType, query: URLSearchParams): ItemData {
    const data = blankItem(type);

    for (const { name, type: fieldType } of entities[type].fields) {
        if (!query.has(name)) {
            continue;
        }

        if (fieldType === 'entity') {
            data.values[name] = Number(query.get(name));
        } else if (fieldType === 'yes_no' || fieldType === 'active') {
            data.values[name] = query.get(name) === 'true';
        } else if (fieldType === 'kinds') {
            data.values[name] = splitTags(query.get(name)!);
        } else {
            data.values[name] = query.get(name);
        }
    }

    for (const { rel } of entities[type].links) {
        const targets = query.getAll(rel).map((key) => key.split(':'));

        if (targets.length > 0) {
            data.links[rel] = targets.map(([entity_type, id]) =>
                linkTo({ entity_type: entity_type as EntityType, id: Number(id) }),
            );
        }
    }

    const lifecycle = lifecycleKeys.find((key) => key === query.get('lifecycle'));

    return {
        ...data,
        lifecycle: lifecycle ?? data.lifecycle,
        tags: query.get('tags') ?? '',
        notes: query.get('notes') ?? '',
    };
}

export function linkTo({ entity_type, id }: EntityKey): LinkTarget {
    return { entity_type, id, share_pct: null, strength: null, dns_url: null };
}

export function textOf(value: FormValue | undefined) {
    return typeof value === 'object' || value === undefined ? '' : String(value);
}

export function isShown({ showWhen }: Field, values: ItemData['values']) {
    return !showWhen || values[showWhen[0]] === showWhen[1];
}

export function isBlank(value: FormValue | undefined) {
    return value === '' || value === null || value === undefined || (Array.isArray(value) && value.length === 0);
}

function payloadValue(field: Field, data: ItemData): FormValue {
    const value = data.values[field.name];

    if (!isShown(field, data.values) || (isBlank(value) && !Array.isArray(value))) {
        return null;
    }

    return field.type === 'number' || (field.type === 'choice' && field.numeric) ? Number(value) : value;
}

export function toPayload(type: EntityType, data: ItemData) {
    const payload: Record<string, FormValue | Record<string, FormValue>> = {};

    for (const field of entities[type].fields) {
        const value = payloadValue(field, data);
        const [group, name] = field.name.split('.');

        if (name) {
            payload[group] = { ...(payload[group] as Record<string, FormValue> | undefined), [name]: value };
        } else {
            payload[group] = value;
        }
    }

    return {
        ...payload,
        details: {
            lifecycle: data.lifecycle,
            tags: data.tags || null,
            notes: data.notes || null,
            not_applicable: data.not_applicable,
            links: entities[type].links.map(({ rel }) => ({
                rel_type: rel,
                targets: (data.links[rel] ?? []).map((target) => ({ ...target })),
            })),
        },
    };
}
