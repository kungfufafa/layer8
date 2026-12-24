import { router } from '@inertiajs/react';
import { toast } from 'sonner';

import { entities } from '@/lib/entities';
import { keyOf } from '@/lib/inventory';
import { editableItem, type ItemData, linkTo, toPayload } from '@/lib/items';
import type { AiProvider, Evaluation, FindingCategory, Suggestion } from '@/types/evaluations';
import type { EntityKey, Item, Lifecycle } from '@/types/inventory';

export const aiProviders: Record<AiProvider, { label: string; name: string; keyUrl?: string }> = {
    anthropic: {
        label: 'Anthropic (Claude)',
        name: 'Claude',
        keyUrl: 'https://platform.claude.com/settings/keys',
    },
    gemini: {
        label: 'Google Gemini',
        name: 'Gemini',
        keyUrl: 'https://aistudio.google.com/apikey',
    },
    openai_compatible: { label: 'OpenAI atau yang kompatibel', name: 'AI' },
};

export const findingCategories: Record<FindingCategory, string> = {
    wrong_data: 'Data salah',
    missing_data: 'Belum lengkap',
    structure: 'Struktur',
    advice: 'Saran',
};

const oneHour = 60 * 60 * 1000;

/** An evaluation that was cut off, such as by a restart, never says that it's over. */
export function isRunning({ status, started_at }: Evaluation) {
    return status === 'running' && Date.now() - Date.parse(started_at) < oneHour;
}

export function isEntityKey(value: Suggestion['value']): value is EntityKey {
    return typeof value === 'object' && value !== null;
}

function withSuggestion(data: ItemData, { entity, field, action, value }: Suggestion): ItemData {
    const link = entities[entity.entity_type].links.find(({ rel }) => rel === field);
    const not_applicable = data.not_applicable.filter((name) => name !== field);

    if (link && isEntityKey(value)) {
        const others = (data.links[link.rel] ?? []).filter((target) => keyOf(target) !== keyOf(value));
        const kept = link.single ? [] : others;

        return {
            ...data,
            not_applicable,
            links: { ...data.links, [link.rel]: action === 'remove' ? others : [...kept, linkTo(value)] },
        };
    }

    if (field === 'lifecycle') {
        return { ...data, lifecycle: value as Lifecycle };
    }

    if (field === 'notes' || field === 'tags') {
        return { ...data, [field]: value ?? '' };
    }

    return {
        ...data,
        not_applicable,
        values: { ...data.values, [field]: isEntityKey(value) ? value.id : value },
    };
}

/** Saves suggestions the way that their forms would, one item after the other. */
export function applySuggestions(suggestions: Suggestion[], items: Record<string, Item>, onFinish: () => void) {
    const next = suggestions.find(({ entity }) => keyOf(entity) in items);

    if (!next) {
        onFinish();

        return;
    }

    const { entity_type: type, id } = next.entity;
    const isOwn = ({ entity }: Suggestion) => keyOf(entity) === keyOf(next.entity);
    const data = suggestions.filter(isOwn).reduce(withSuggestion, editableItem(type, items[keyOf(next.entity)]));
    const others = suggestions.filter((suggestion) => !isOwn(suggestion));

    router.put(`${entities[type].path}/${id}`, toPayload(type, data), {
        preserveScroll: true,
        preserveState: true,
        onSuccess: () => applySuggestions(others, items, onFinish),
        onError: (errors) => {
            toast.error(Object.values(errors).join(' '));
            onFinish();
        },
    });
}
