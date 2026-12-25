import type { Suggestion } from '@/types/evaluations';
import type { EntityKey, EntityType, Item } from '@/types/inventory';

export interface ChatConnection {
    id: number;
    name: string;
    model: string;
}

export interface ChatSummary {
    id: string;
    title: string;
    ai_connection_id: number | null;
    updated_at: string;
}

export interface TextPart {
    type: 'text';
    text: string;
}

export interface ThoughtPart {
    type: 'thought';
    text: string;
}

export interface StepPart {
    type: 'step';
    id: string;
    name: string;
    /** What the AI filled in for the tool, as far as the panel says something about it. */
    arguments: {
        item_type?: string;
        item_types?: string[];
        text?: string;
        keys?: string[];
        item?: string;
        names?: string[];
        domains?: string[];
        hosts?: string[];
    };
    is_failed?: boolean;
}

/** What the AI did on the way to an answer, and what it said. */
export type ChatPart = TextPart | ThoughtPart | StepPart;

/** What is streamed while the AI is still answering. */
export type ChatEvent = ChatPart | { type: 'failure'; message: string };

/** A new item that the AI filled in, for someone to check and save. */
export interface Draft {
    /** What others point at it with. */
    name: string | null;
    entity_type: EntityType;
    values: { field: string; value: Suggestion['value'] }[];
    saved: EntityKey | null;
    /** Whether it's also added at a provider, which is decided in the form. */
    is_published: boolean;
}

export interface Turn {
    question: string;
    parts: ChatPart[];
    suggestions: Suggestion[];
    drafts: Draft[];
    is_answered: boolean;
    failure?: string;
}

export interface Chat {
    id: string | null;
    turns: Turn[];
    /** The items that a suggestion can still change, by key. */
    items: Record<string, Item>;
}
