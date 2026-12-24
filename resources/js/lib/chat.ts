import { entities } from '@/lib/entities';
import { isEntityKey } from '@/lib/evaluations';
import { keyOf } from '@/lib/inventory';
import type { Chat, ChatConnection, ChatEvent, ChatPart, ChatSummary, Draft, Turn } from '@/types/chat';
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

/** A message that wasn't accepted, such as one with a password in it. */
export class RefusedMessage extends Error {}

function readCookie(name: string) {
    const cookie = document.cookie.split('; ').find((part) => part.startsWith(`${name}=`));

    return cookie ? decodeURIComponent(cookie.slice(name.length + 1)) : '';
}

async function request(method: string, url: string, body?: object, signal?: AbortSignal) {
    // Without the first two headers, the server takes this for a page and goes back to it after the next save...
    const response = await fetch(url, {
        method,
        headers: {
            Accept: 'application/json',
            'X-Requested-With': 'XMLHttpRequest',
            'X-XSRF-TOKEN': readCookie('XSRF-TOKEN'),
            ...(body && { 'Content-Type': 'application/json' }),
        },
        body: body && JSON.stringify(body),
        signal,
    });

    if (response.status === 422) {
        const { errors } = (await response.json()) as { errors: Record<string, string[]> };

        throw new RefusedMessage(Object.values(errors).flat().join(' '));
    }

    if (!response.ok) {
        throw new Error(
            response.status === 401 || response.status === 419
                ? 'Sesi login Anda sudah habis. Muat ulang halaman ini, lalu login lagi.'
                : 'Layer8 tidak bisa menjawab sekarang. Coba lagi sebentar lagi.',
        );
    }

    return response;
}

export async function loadChats() {
    const response = await request('GET', '/conversations');

    return (await response.json()) as { connections: ChatConnection[]; conversations: ChatSummary[] };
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

    return type in entities && Number(id) > 0 ? { entity_type: type as EntityType, id: Number(id) } : null;
}

/** Links to the form of a new item with what the AI filled in. */
export function hrefOfDraft({ entity_type, values }: Draft) {
    const { path, links } = entities[entity_type];
    const query = new URLSearchParams();

    for (const { field, value } of values) {
        if (!isEntityKey(value)) {
            query.append(field, String(value));
        } else if (links.some(({ rel }) => rel === field)) {
            query.append(field, keyOf(value));
        } else {
            query.append(field, String(value.id));
        }
    }

    return `${path}?add&${query}`;
}
