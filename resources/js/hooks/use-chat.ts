import { useCallback, useEffect, useRef, useState } from 'react';
import { toast } from 'sonner';

import {
    addEvent,
    ask,
    blankChat,
    type ChatContext,
    converse,
    deleteChat,
    loadChat,
    loadChats,
    RefusedMessage,
    startChat,
} from '@/lib/chat';
import { applySuggestions } from '@/lib/evaluations';
import type { Chat, ChatConnection, ChatSummary, Turn } from '@/types/chat';
import type { Suggestion } from '@/types/evaluations';

interface Overview {
    connections: ChatConnection[];
    conversations: ChatSummary[];
}

function replaceLast(turns: Turn[], change: (turn: Turn) => Turn) {
    return turns.map((turn, index) => (index === turns.length - 1 ? change(turn) : turn));
}

const showError = (error: unknown) => toast.error((error as Error).message);

/** A chat with an AI, which goes on answering while someone visits other pages. */
export function useChat() {
    const [overview, setOverview] = useState<Overview | null>(null);
    const [chat, setChat] = useState(blankChat);
    /** Changes when another chat is opened, but not when a new one gets its ID. */
    const [opened, setOpened] = useState(0);
    const [connectionId, setConnectionId] = useState<number | null>(null);
    const [isAnswering, setIsAnswering] = useState(false);
    const [isApplying, setIsApplying] = useState(false);
    const answering = useRef<AbortController | null>(null);

    const connections = overview?.connections ?? [];
    const connection = connections.find(({ id }) => id === connectionId) ?? connections[0];

    const refresh = useCallback(() => loadChats().then(setOverview, showError), []);
    const stop = useCallback(() => answering.current?.abort(), []);

    useEffect(() => stop, [stop]);

    const show = (next: Chat) => {
        stop();
        answering.current = null;
        setIsAnswering(false);
        setChat(next);
        setOpened((count) => count + 1);
    };

    const open = async ({ id, ai_connection_id }: ChatSummary) => {
        try {
            show(await loadChat(id));
            setConnectionId(ai_connection_id ?? connectionId);
        } catch (error) {
            showError(error);
        }
    };

    const remove = async () => {
        if (!chat.id) {
            return;
        }

        try {
            stop();
            await deleteChat(chat.id);
            show(blankChat);
            await refresh();
        } catch (error) {
            showError(error);
        }
    };

    /** Says something, unless it's refused. Then the reason is returned. */
    const send = async (text: string, context: ChatContext): Promise<string | null> => {
        const controller = new AbortController();
        /** Changes the chat, unless another one was opened in the meantime. */
        const change = (next: (current: Chat) => Chat) => {
            if (answering.current === controller) {
                setChat(next);
            }
        };
        const previous = chat.turns;
        const last = previous.at(-1);
        const isAnotherTry = last?.is_answered === false && last.question === text;
        let id = chat.id;

        answering.current = controller;
        setIsAnswering(true);
        setChat({ ...chat, turns: [...(isAnotherTry ? previous.slice(0, -1) : previous), ask(text)] });

        try {
            id ??= await startChat(text);
            change((current) => ({ ...current, id }));

            const message = { text, ai_connection_id: connection.id, ...context };
            let failure: string | undefined;

            for await (const event of converse(id, message, controller.signal)) {
                if (event.type === 'failure') {
                    failure = event.message;
                }

                change((current) => ({
                    ...current,
                    turns: replaceLast(current.turns, (turn) => addEvent(turn, event)),
                }));
            }

            const saved = await loadChat(id);

            change(() => ({ ...saved, turns: replaceLast(saved.turns, (turn) => ({ ...turn, failure })) }));
        } catch (error) {
            if (error instanceof RefusedMessage) {
                change((current) => ({ ...current, turns: previous }));

                return error.message;
            }

            const failure = controller.signal.aborted ? 'Dihentikan.' : (error as Error).message;

            change((current) => ({
                ...current,
                turns: replaceLast(current.turns, (turn) => ({ ...turn, failure })),
            }));
        } finally {
            if (answering.current === controller) {
                answering.current = null;
                setIsAnswering(false);
            }
            void refresh();
        }

        return null;
    };

    const apply = (suggestions: Suggestion[]) => {
        setIsApplying(true);
        applySuggestions(suggestions, chat.items, () => {
            setIsApplying(false);

            if (chat.id) {
                loadChat(chat.id).then(
                    (saved) => setChat((current) => (current.id === saved.id ? saved : current)),
                    showError,
                );
            }
        });
    };

    return {
        overview,
        chat,
        opened,
        connection,
        setConnectionId,
        isAnswering,
        isApplying,
        refresh,
        open,
        startOver: () => show(blankChat),
        remove,
        send,
        stop,
        apply,
    };
}
