import { toast } from 'sonner';

import { entities } from '@/lib/entities';
import { isEntityKey, isNewKey } from '@/lib/evaluations';
import { request } from '@/lib/http';
import { keyOf, splitTags } from '@/lib/inventory';
import { editableItem, isBlank, type ItemData, linkTo, markOf, prefilledItem, toPayload } from '@/lib/items';
import type { Chat, Draft, Turn } from '@/types/chat';
import type { Suggestion } from '@/types/evaluations';
import type { Item, Lifecycle } from '@/types/inventory';

/** One message at a time says that something was saved, except when it offers to undo that. */
export const savedToast = 'saved';

export interface Outcome {
    saved: number;
    /** What couldn't be saved, with the reason. */
    failures: string[];
}

function withSuggestion(data: ItemData, { entity, field: name, action, value }: Suggestion): ItemData {
    const { fields, links } = entities[entity.entity_type];
    const link = links.find(({ rel }) => rel === name);
    const field = fields.find((field) => field.name === name);
    const mark = field ? markOf(field) : name;
    const not_applicable = data.not_applicable.filter((other) => other !== mark);

    if (action === 'not_applicable') {
        return {
            ...data,
            not_applicable: [...not_applicable, mark],
            values: field ? { ...data.values, [name]: null } : data.values,
            links: link ? { ...data.links, [link.rel]: [] } : data.links,
        };
    }

    if (link && isEntityKey(value)) {
        const others = (data.links[link.rel] ?? []).filter((target) => keyOf(target) !== keyOf(value));
        const kept = link.single ? [] : others;

        return {
            ...data,
            not_applicable,
            links: { ...data.links, [link.rel]: action === 'remove' ? others : [...kept, linkTo(value)] },
        };
    }

    if (name === 'lifecycle') {
        return { ...data, lifecycle: value as Lifecycle };
    }

    if (name === 'notes' || name === 'tags') {
        return { ...data, [name]: value ?? '' };
    }

    if (field?.type === 'kinds') {
        return { ...data, values: { ...data.values, [name]: typeof value === 'string' ? splitTags(value) : [] } };
    }

    return {
        ...data,
        not_applicable,
        values: { ...data.values, [name]: isEntityKey(value) ? value.id : isNewKey(value) ? null : value },
    };
}

/** What the AI filled in, the way that links to forms have it. What isn't saved yet can't be part of that. */
function queryOf({ entity_type, values }: Draft) {
    const { links } = entities[entity_type];
    const query = new URLSearchParams();

    for (const { field, value } of values) {
        if (isEntityKey(value)) {
            query.append(field, links.some(({ rel }) => rel === field) ? keyOf(value) : String(value.id));
        } else if (!isNewKey(value)) {
            query.append(field, String(value));
        }
    }

    return query;
}

export function hrefOfDraft(draft: Draft) {
    return `${entities[draft.entity_type].path}?add&${queryOf(draft)}`;
}

/** Whether a new item can be added right away, without anything for someone to fill in or to decide. */
export function isReady(draft: Draft) {
    const { values } = prefilledItem(draft.entity_type, queryOf(draft));
    const isGiven = (name: string) => draft.values.some(({ field }) => field === name);

    return (
        !draft.is_published &&
        entities[draft.entity_type].fields.every(
            ({ name, required }) => !required || !isBlank(values[name]) || isGiven(name),
        )
    );
}

/** What a new item is called, if it has a name of its own. */
export function nameOf({ entity_type, values }: Draft) {
    const field = entities[entity_type].fields.find(({ required, type }) => required && type === 'text');

    const value = values.find((value) => value.field === field?.name)?.value;

    return typeof value === 'string' ? value : undefined;
}

/** Saves suggestions the way that their forms would. One that isn't accepted doesn't hold up the others. */
export async function saveSuggestions(suggestions: Suggestion[], items: Record<string, Item>): Promise<Outcome> {
    const outcome: Outcome = { saved: 0, failures: [] };
    const keys = new Set(suggestions.map(({ entity }) => keyOf(entity)).filter((key) => key in items));

    for (const key of keys) {
        const own = suggestions.filter(({ entity }) => keyOf(entity) === key);
        const { entity_type: type, id } = own[0].entity;
        const data = own.reduce(withSuggestion, editableItem(type, items[key]));

        try {
            await request('PUT', `${entities[type].path}/${id}`, toPayload(type, data));
            outcome.saved += 1;
        } catch (error) {
            outcome.failures.push(`${items[key].label}: ${(error as Error).message}`);
        }
    }

    return outcome;
}

const waitsFor = (turn: Turn, value: Suggestion['value']) =>
    isNewKey(value) ? turn.drafts.find(({ name, saved }) => name === value.new && !saved) : undefined;

/** Adds the new items that others point at, and those that these point at themselves. */
function withNeeded(turn: Turn, drafts: Draft[], suggestions: Suggestion[]) {
    const all = new Set(drafts);
    const values = [...drafts.flatMap((draft) => draft.values), ...suggestions].map(({ value }) => value);

    for (const value of values) {
        const needed = waitsFor(turn, value);

        if (needed && !all.has(needed)) {
            all.add(needed);
            values.push(...needed.values.map((other) => other.value));
        }
    }

    return [...all];
}

/**
 * Saves what was proposed in a turn. New items go first, and in the right order, because the others can point at
 * them. The chat is loaded again to find out what they were saved as.
 */
export async function saveProposals(
    before: Turn,
    drafts: Draft[],
    suggestions: Suggestion[],
    load: () => Promise<{ chat: Chat; turn: Turn }>,
): Promise<Outcome> {
    const outcome: Outcome = { saved: 0, failures: [] };
    let waiting = withNeeded(before, drafts, suggestions).map((draft) => before.drafts.indexOf(draft));
    let { chat, turn } = await load();
    let isOutdated = false;

    while (waiting.length > 0) {
        const next = waiting.find((index) => !turn.drafts[index].values.some(({ value }) => waitsFor(turn, value)));

        if (next === undefined && !isOutdated) {
            break;
        }

        if (next === undefined) {
            ({ chat, turn } = await load());
            isOutdated = false;
            continue;
        }

        const draft = turn.drafts[next];
        const { path, label } = entities[draft.entity_type];
        waiting = waiting.filter((index) => index !== next);

        if (draft.saved) {
            continue;
        }

        try {
            await request('POST', path, toPayload(draft.entity_type, prefilledItem(draft.entity_type, queryOf(draft))));
            outcome.saved += 1;
            isOutdated = true;
        } catch (error) {
            outcome.failures.push(`${nameOf(draft) ?? label}: ${(error as Error).message}`);
        }
    }

    if (isOutdated) {
        ({ chat, turn } = await load());
    }

    const resolved = suggestions.map((suggestion) => {
        const { value } = suggestion;
        const saved = isNewKey(value) && turn.drafts.find(({ name }) => name === value.new)?.saved;

        return saved ? { ...suggestion, value: saved } : suggestion;
    });
    const changed = await saveSuggestions(
        resolved.filter(({ value }) => !isNewKey(value)),
        chat.items,
    );
    const left = waiting.length + resolved.filter(({ value }) => isNewKey(value)).length;

    if (left > 0) {
        changed.failures.push(`${left} lainnya menunggu data baru yang belum tersimpan.`);
    }

    return { saved: outcome.saved + changed.saved, failures: [...outcome.failures, ...changed.failures] };
}

/** Shows how it went, once the page was loaded again: that brings the message of the server about the last save. */
export function showOutcome({ saved, failures }: Outcome) {
    if (saved > 1) {
        toast.success(`${saved} data tersimpan.`, { id: savedToast });
    }

    if (failures.length > 0) {
        toast.error('Ada yang belum tersimpan', {
            description: [...new Set(failures)].join('\n'),
            descriptionClassName: 'whitespace-pre-line wrap-anywhere',
            duration: 15_000,
        });
    }
}
