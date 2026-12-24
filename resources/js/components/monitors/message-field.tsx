import { router } from '@inertiajs/react';
import { IconSend } from '@tabler/icons-react';
import { type ReactNode, useRef, useState } from 'react';

import { FormField } from '@/components/form-field';
import { Button } from '@/components/ui/button';
import { Textarea } from '@/components/ui/textarea';
import { alertKinds, exampleOf, variablesOf } from '@/lib/monitors';
import type { AlertKind } from '@/types/monitors';

/** The markup that Telegram shows, of which only the plain ones matter for a preview. */
const tags = ['b', 'strong', 'i', 'em', 'u', 's', 'code', 'pre', 'blockquote'] as const;

function render(nodes: NodeListOf<ChildNode>): ReactNode[] {
    return [...nodes].map((node, index) => {
        const Tag = tags.find((tag) => tag === node.nodeName.toLowerCase());
        const content = node.nodeType === Node.TEXT_NODE ? node.textContent : render(node.childNodes);

        return Tag ? <Tag key={index}>{content}</Tag> : <span key={index}>{content}</span>;
    });
}

function Preview({ text }: { text: string }) {
    const { body } = new DOMParser().parseFromString(text, 'text/html');

    return (
        <div
            aria-label="Contoh pesan"
            className="max-h-48 w-fit max-w-full overflow-y-auto rounded-lg rounded-bl-xs bg-background-tertiary px-3 py-2 wrap-anywhere whitespace-pre-wrap"
        >
            {render(body.childNodes)}
        </div>
    );
}

interface Props {
    kind: AlertKind;
    value: string;
    error?: string;
    onChange: (value: string) => void;
    /** What it takes to send an example, next to the message itself. */
    chat: Record<string, string | number | boolean | null>;
    onRefuse: (errors: Record<string, string>) => void;
}

/** What is said about one kind of event, with an example of how it looks. */
export function MessageField({ kind, value, error, onChange, chat, onRefuse }: Props) {
    const [isSending, setIsSending] = useState(false);
    const textarea = useRef<HTMLTextAreaElement>(null);
    const { initial } = alertKinds[kind];

    const insert = (variable: string) => {
        const field = textarea.current;

        if (!field) {
            return;
        }

        const { selectionStart, selectionEnd } = field;
        onChange(value.slice(0, selectionStart) + variable + value.slice(selectionEnd));
        requestAnimationFrame(() => {
            field.focus();
            field.setSelectionRange(selectionStart + variable.length, selectionStart + variable.length);
        });
    };

    const sendExample = () =>
        router.post(
            '/telegram-messages',
            { ...chat, kind, message: value },
            {
                preserveScroll: true,
                preserveState: true,
                only: ['channels'],
                onStart: () => setIsSending(true),
                onFinish: () => setIsSending(false),
                onError: onRefuse,
            },
        );

    return (
        <div className="flex flex-col gap-3">
            <FormField
                id="message"
                label="Isi pesan"
                hint={
                    <>
                        Boleh pakai <code className="font-mono">{'<b>'}</code>,{' '}
                        <code className="font-mono">{'<i>'}</code>, dan <code className="font-mono">{'<code>'}</code>.
                    </>
                }
                error={error}
                action={
                    value !== initial && (
                        <Button type="button" variant="link" size="xs" onClick={() => onChange(initial)}>
                            Kembalikan ke awal
                        </Button>
                    )
                }
            >
                <Textarea
                    ref={textarea}
                    id="message"
                    className="max-h-48"
                    value={value}
                    aria-invalid={Boolean(error)}
                    onChange={(event) => onChange(event.target.value)}
                />
            </FormField>
            <div className="flex flex-wrap gap-1">
                {variablesOf(kind).map(({ name, label }) => (
                    <Button
                        key={name}
                        type="button"
                        variant="outline"
                        size="xs"
                        className="font-mono"
                        title={label}
                        onClick={() => insert(`{${name}}`)}
                    >
                        {`{${name}}`}
                    </Button>
                ))}
            </div>
            <div className="flex items-end justify-between gap-3">
                <Preview text={exampleOf(kind, value)} />
                <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    className="shrink-0"
                    disabled={isSending}
                    onClick={sendExample}
                >
                    <IconSend /> {isSending ? 'Mengirim...' : 'Kirim tes'}
                </Button>
            </div>
        </div>
    );
}
