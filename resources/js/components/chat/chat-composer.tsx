import {
    IconArrowUp,
    IconCheck,
    IconChevronDown,
    IconPencil,
    IconPlayerStopFilled,
    IconPlus,
} from '@tabler/icons-react';
import { useEffect, useRef, useState } from 'react';

import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { InputGroup, InputGroupAddon, InputGroupButton, InputGroupTextarea } from '@/components/ui/input-group';
import { useChatPanel } from '@/hooks/use-chat-panel';
import { useRole } from '@/hooks/use-role';
import type { AiConnection } from '@/types/evaluations';

interface Props {
    isOpen: boolean;
    connections: AiConnection[];
    connection: AiConnection;
    isAnswering: boolean;
    onPick: (id: number) => void;
    /** Opens the form for a connection, or for a new one. */
    onSetUp: (connection?: AiConnection) => void;
    /** Resolves to the reason when a message isn't accepted. */
    onSend: (text: string) => Promise<string | null>;
    onStop: () => void;
}

/** The most that the server takes. */
const MAX_MESSAGE_LENGTH = 10_000;

const addBelow = (typed: string, text: string) =>
    (typed.trim() ? `${typed.trimEnd()}\n\n${text}` : text).slice(0, MAX_MESSAGE_LENGTH);

export function ChatComposer({ isOpen, connections, connection, isAnswering, onPick, onSetUp, onSend, onStop }: Props) {
    const [text, setText] = useState('');
    const [refusal, setRefusal] = useState<string | null>(null);
    const { draft } = useChatPanel();
    const [takenDraft, setTakenDraft] = useState<typeof draft>(null);
    const input = useRef<HTMLTextAreaElement>(null);
    const canSend = !isAnswering && text.trim() !== '';

    if (draft && draft !== takenDraft) {
        setTakenDraft(draft);
        setText(addBelow(text, draft.text));
    }

    useEffect(() => {
        const field = input.current;

        if (isOpen && field) {
            field.focus();
            field.setSelectionRange(field.value.length, field.value.length);
        }
    }, [isOpen, draft]);

    const send = async () => {
        if (!canSend) {
            return;
        }

        const message = text.trim();
        setText('');
        setRefusal(null);

        const reason = await onSend(message);

        if (reason) {
            setRefusal(reason);
            setText((typed) => typed || message);
        }
    };

    return (
        <form
            className="flex shrink-0 flex-col gap-1.5 p-3 pt-2"
            onSubmit={(event) => {
                event.preventDefault();
                void send();
            }}
        >
            {refusal && (
                <p role="alert" className="text-destructive">
                    {refusal}
                </p>
            )}
            <InputGroup>
                <InputGroupTextarea
                    ref={input}
                    aria-label="Pesan"
                    placeholder="Tanya atau minta sesuatu..."
                    className="max-h-40 min-h-10"
                    maxLength={MAX_MESSAGE_LENGTH}
                    value={text}
                    aria-invalid={refusal !== null}
                    onChange={(event) => setText(event.target.value)}
                    onKeyDown={(event) => {
                        if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) {
                            event.preventDefault();
                            void send();
                        }
                    }}
                />
                <InputGroupAddon align="block-end">
                    <ConnectionMenu
                        connections={connections}
                        connection={connection}
                        onPick={onPick}
                        onSetUp={onSetUp}
                    />
                    {isAnswering ? (
                        <InputGroupButton
                            variant="default"
                            size="icon-xs"
                            className="ml-auto"
                            aria-label="Hentikan"
                            onClick={onStop}
                        >
                            <IconPlayerStopFilled />
                        </InputGroupButton>
                    ) : (
                        <InputGroupButton
                            type="submit"
                            variant="default"
                            size="icon-xs"
                            className="ml-auto"
                            aria-label="Kirim"
                            disabled={!canSend}
                        >
                            <IconArrowUp />
                        </InputGroupButton>
                    )}
                </InputGroupAddon>
            </InputGroup>
            <p className="text-center text-xs text-foreground-light">
                AI bisa keliru. Data baru berubah kalau Anda klik Terapkan.
            </p>
        </form>
    );
}

/** Picks who answers, and is also where an admin changes the API key and model. */
function ConnectionMenu({
    connections,
    connection,
    onPick,
    onSetUp,
}: Pick<Props, 'connections' | 'connection' | 'onPick' | 'onSetUp'>) {
    const { isAdmin } = useRole();
    const isOnly = connections.length === 1;

    if (isOnly && !isAdmin) {
        return <span className="truncate text-xs font-normal text-foreground-light">{connection.model}</span>;
    }

    return (
        <DropdownMenu>
            <DropdownMenuTrigger
                render={<InputGroupButton className="min-w-0 text-xs text-muted-foreground" aria-label="Model AI" />}
            >
                <span className="truncate">{isOnly ? connection.model : connection.name}</span> <IconChevronDown />
            </DropdownMenuTrigger>
            <DropdownMenuContent side="top" className="w-auto">
                {connections.map(({ id, name, model }) => (
                    <DropdownMenuItem key={id} onClick={() => onPick(id)}>
                        {name}
                        <span className="text-xs text-muted-foreground">{model}</span>
                        {id === connection.id && <IconCheck className="ml-auto" />}
                    </DropdownMenuItem>
                ))}
                {isAdmin && (
                    <>
                        <DropdownMenuSeparator />
                        <DropdownMenuItem onClick={() => onSetUp(connection)}>
                            <IconPencil /> Ubah API key dan model
                        </DropdownMenuItem>
                        <DropdownMenuItem onClick={() => onSetUp()}>
                            <IconPlus /> Hubungkan AI lain
                        </DropdownMenuItem>
                    </>
                )}
            </DropdownMenuContent>
        </DropdownMenu>
    );
}
