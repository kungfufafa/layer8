import { IconArrowUp, IconCheck, IconChevronDown, IconPlayerStopFilled } from '@tabler/icons-react';
import { useEffect, useRef, useState } from 'react';

import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { InputGroup, InputGroupAddon, InputGroupButton, InputGroupTextarea } from '@/components/ui/input-group';
import type { ChatConnection } from '@/types/chat';

interface Props {
    isOpen: boolean;
    connections: ChatConnection[];
    connection: ChatConnection;
    isAnswering: boolean;
    onConnect: (id: number) => void;
    /** Resolves to the reason when a message isn't accepted. */
    onSend: (text: string) => Promise<string | null>;
    onStop: () => void;
}

export function ChatComposer({ isOpen, connections, connection, isAnswering, onConnect, onSend, onStop }: Props) {
    const [text, setText] = useState('');
    const [refusal, setRefusal] = useState<string | null>(null);
    const input = useRef<HTMLTextAreaElement>(null);
    const canSend = !isAnswering && text.trim() !== '';

    useEffect(() => {
        if (isOpen) {
            input.current?.focus();
        }
    }, [isOpen]);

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
                    maxLength={10_000}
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
                    <ConnectionPicker connections={connections} connection={connection} onConnect={onConnect} />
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

function ConnectionPicker({
    connections,
    connection,
    onConnect,
}: Pick<Props, 'connections' | 'connection' | 'onConnect'>) {
    if (connections.length === 1) {
        return <span className="truncate text-xs font-normal text-foreground-light">{connection.model}</span>;
    }

    return (
        <DropdownMenu>
            <DropdownMenuTrigger render={<InputGroupButton className="min-w-0 text-xs text-muted-foreground" />}>
                <span className="truncate">{connection.name}</span> <IconChevronDown />
            </DropdownMenuTrigger>
            <DropdownMenuContent side="top" className="w-auto">
                {connections.map(({ id, name, model }) => (
                    <DropdownMenuItem key={id} onClick={() => onConnect(id)}>
                        {name}
                        <span className="text-xs text-muted-foreground">{model}</span>
                        {id === connection.id && <IconCheck className="ml-auto" />}
                    </DropdownMenuItem>
                ))}
            </DropdownMenuContent>
        </DropdownMenu>
    );
}
