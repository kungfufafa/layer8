import { entities } from '@/lib/entities';
import { request } from '@/lib/http';
import type { Chat, ChatEvent, ChatPart, ChatSummary, Turn } from '@/types/chat';
import type { AiConnection, DefaultModels } from '@/types/evaluations';
import type { EntityKey, EntityType } from '@/types/inventory';

export const blankChat: Chat = { id: null, turns: [], items: {} };

/** What someone looks at while they write, which the AI can ask for. */
export interface ChatContext {
    page: string;
    item: EntityKey | null;
}

interface Message extends ChatContext {
    text: string;
    ai_connection_id: number;
}

/** What can be chatted with, and what was said before. */
export interface ChatOverview {
    connections: AiConnection[];
    default_models: DefaultModels;
    conversations: ChatSummary[];
}

export async function loadChats() {
    const response = await request('GET', '/conversations');

    return (await response.json()) as ChatOverview;
}

export async function loadChat(id: string) {
    const response = await request('GET', `/conversations/${id}`);

    return (await response.json()) as Chat;
}

export async function startChat(text: string) {
    const response = await request('POST', '/conversations', { text });

    return ((await response.json()) as { id: string }).id;
}

export async function deleteChat(id: string) {
    await request('DELETE', `/conversations/${id}`);
}

/** Sends a message, and yields what the AI does and says as soon as that is known. */
export async function* converse(id: string, message: Message, signal: AbortSignal): AsyncGenerator<ChatEvent> {
    const timezone = Intl.DateTimeFormat().resolvedOptions().timeZone;
    const response = await request('POST', `/conversations/${id}/messages`, { ...message, timezone }, signal);
    const reader = response.body!.pipeThrough(new TextDecoderStream()).getReader();
    let received = '';

    for (;;) {
        const { done, value } = await reader.read();

        if (done) {
            return;
        }

        const events = (received + value).split('\n\n');
        received = events.pop()!;

        for (const event of events) {
            const data = event.split('\n').find((line) => line.startsWith('data:'));

            if (data) {
                yield JSON.parse(data.slice('data:'.length)) as ChatEvent;
            }
        }
    }
}

export function ask(question: string): Turn {
    return { question, parts: [], suggestions: [], drafts: [], is_answered: false };
}

/** Adds something that was just streamed, which is often only the next few letters. */
export function addEvent(turn: Turn, event: ChatEvent): Turn {
    if (event.type === 'failure') {
        return { ...turn, failure: event.message };
    }

    const last = turn.parts.at(-1);

    if (event.type !== 'step' && last?.type === event.type) {
        return { ...turn, parts: [...turn.parts.slice(0, -1), { ...last, text: last.text + event.text }] };
    }

    return { ...turn, parts: [...turn.parts, event] };
}

export type PartGroup =
    | { type: 'text'; text: string }
    | { type: 'steps'; parts: Exclude<ChatPart, { type: 'text' }>[] };

/** Puts the steps between two texts together. */
export function groupParts(parts: ChatPart[]) {
    const groups: PartGroup[] = [];

    for (const part of parts) {
        const last = groups.at(-1);

        if (part.type === 'text') {
            groups.push(part);
        } else if (last?.type === 'steps') {
            last.parts.push(part);
        } else {
            groups.push({ type: 'steps', parts: [part] });
        }
    }

    return groups;
}

/** Reads a key such as `domain:3`. */
export function readKey(text: string): EntityKey | null {
    const [type, id] = text.split(':');

    return Object.hasOwn(entities, type) && Number(id) > 0 ? { entity_type: type as EntityType, id: Number(id) } : null;
}
