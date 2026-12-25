import type { EntityKey, EntityType, Severity, Value } from '@/types/inventory';

export type AiProvider = 'anthropic' | 'gemini' | 'openai_compatible';

export interface AiConnection {
    id: number;
    name: string;
    provider: AiProvider;
    base_url: string | null;
    model: string;
    has_key: boolean;
    runs_weekly: boolean;
}

/** The model that is filled in for each provider at first. */
export type DefaultModels = Partial<Record<AiProvider, string>>;

export interface AiModel {
    id: string;
    name: string;
}

export interface Evaluation {
    id: number;
    ai_connection_id: number | null;
    model: string;
    status: 'running' | 'succeeded' | 'failed';
    summary: string | null;
    input_tokens: number | null;
    output_tokens: number | null;
    failure: string | null;
    started_at: string;
    finished_at: string | null;
}

export type FindingCategory = 'wrong_data' | 'missing_data' | 'structure' | 'advice';

/** A new item that isn't saved yet, which others can already point at. */
export interface NewKey {
    new: string;
    entity_type: EntityType;
    label: string;
}

export interface Suggestion {
    entity: EntityKey;
    /** The name of a field, or of a relation. */
    field: string;
    action: 'set' | 'remove' | 'not_applicable';
    value: Value | EntityKey | NewKey;
    current: Value | EntityKey;
    is_done: boolean;
}

export interface Finding {
    id: number;
    category: FindingCategory;
    severity: Severity;
    title: string;
    explanation: string;
    entities: EntityKey[];
    suggestions: Suggestion[];
    dismissed_at: string | null;
}
