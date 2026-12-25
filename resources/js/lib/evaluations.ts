import type { AiProvider, Evaluation, FindingCategory, NewKey, Suggestion } from '@/types/evaluations';
import type { EntityKey } from '@/types/inventory';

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
    return typeof value === 'object' && value !== null && 'id' in value;
}

export function isNewKey(value: Suggestion['value']): value is NewKey {
    return typeof value === 'object' && value !== null && 'new' in value;
}
