import { router } from '@inertiajs/react';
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
    startChat,
} from '@/lib/chat';
import { Refusal } from '@/lib/http';
import { saveProposals, showOutcome } from '@/lib/proposals';
import type { Chat, ChatConnection, ChatSummary, Draft, Turn } from '@/types/chat';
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
    const [isSaving, setIsSaving] = useState(false);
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
            if (error instanceof Refusal) {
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

    /** Saves what was proposed in an answer, which goes on while someone visits other pages. */
    const save = async (index: number, drafts: Draft[], suggestions: Suggestion[]) => {
        const { id, turns } = chat;

        if (!id) {
            return;
        }

        const load = async () => {
            const saved = await loadChat(id);
            setChat((current) => (current.id === id ? saved : current));

            return { chat: saved, turn: saved.turns[index] };
        };

        setIsSaving(true);

        try {
            const outcome = await saveProposals(turns[index], drafts, suggestions, load);
            router.reload({ onFinish: () => showOutcome(outcome) });
            await load();
        } catch (error) {
            showError(error);
        } finally {
            setIsSaving(false);
        }
    };

    return {
        overview,
        chat,
        opened,
        connection,
        setConnectionId,
        isAnswering,
        isSaving,
        refresh,
        open,
        startOver: () => show(blankChat),
        remove,
        send,
        stop,
        save,
    };
}
