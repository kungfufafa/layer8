import type { EntityKey, Severity, Value } from '@/types/inventory';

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

export interface Suggestion {
    entity: EntityKey;
    /** The name of a field, or of a relation. */
    field: string;
    action: 'set' | 'remove';
    value: Value | EntityKey;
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
