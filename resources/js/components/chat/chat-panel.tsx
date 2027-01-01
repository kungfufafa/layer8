import { usePage } from '@inertiajs/react';
import { IconCheck, IconHistory, IconPlus, IconSparkles, IconTrash, IconX } from '@tabler/icons-react';
import { cn } from 'cn';
import { Fragment, useEffect, useState } from 'react';

import { ChatComposer } from '@/components/chat/chat-composer';
import { ChatAnswer, ChatQuestion } from '@/components/chat/chat-turn';
import { CopyBlock } from '@/components/copy-block';
import { ConnectionForm } from '@/components/evaluations/connection-form';
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import {
    MessageScroller,
    MessageScrollerButton,
    MessageScrollerContent,
    MessageScrollerItem,
    MessageScrollerProvider,
    MessageScrollerViewport,
} from '@/components/ui/message-scroller';
import { useChat } from '@/hooks/use-chat';
import { useChatPanel } from '@/hooks/use-chat-panel';
import { useDirectory } from '@/hooks/use-directory';
import { useRole } from '@/hooks/use-role';
import { formatDateTime } from '@/lib/inventory';
import { whereIs } from '@/lib/navigation';
import type { AiConnection } from '@/types/evaluations';
import type { EntityKey } from '@/types/inventory';

const questions = [
    'Apa yang perlu dibereskan duluan?',
    'Cocokkan semua domain dengan data registry',
    'Domain dan langganan mana yang sebentar lagi habis?',
    'Berapa total biaya per bulan?',
    'Data mana yang belum dibackup?',
];

/** From this width on, there is room for the chat next to the page instead of over it. */
const wide = '(min-width: 80rem)';

export default function ChatPanel({ isOpen, onClose }: { isOpen: boolean; onClose: () => void }) {
    const page = usePage();
    const chat = useChat();
    const [isRemoving, setIsRemoving] = useState(false);
    /** The connection that the form is open for, without one when it's for a new one. */
    const [setUp, setSetUp] = useState<{ connection?: AiConnection } | null>(null);
    const { overview, connection, refresh } = chat;
    const { turns } = chat.chat;

    useEffect(() => {
        if (isOpen) {
            void refresh();
        }
    }, [isOpen, refresh, page]);

    const send = (text: string) => chat.send(text, whereIs(page.url));

    return (
        <aside
            aria-label="Tanya AI"
            className={cn(
                'flex h-svh w-[400px] shrink-0 flex-col bg-sidebar pr-3 pb-3 max-xl:fixed max-xl:top-0 max-xl:right-0 max-xl:z-30 max-xl:border-l max-xl:pl-3 max-md:w-full max-md:border-l-0',
                !isOpen && 'hidden',
            )}
            onKeyDown={(event) => {
                if (event.key === 'Escape' && !event.defaultPrevented) {
                    event.preventDefault();
                    onClose();
                }
            }}
        >
            <header className="flex h-12 shrink-0 items-center gap-1">
                <IconSparkles className="mr-1 size-4 text-foreground-secondary" />
                <h2 className="mr-auto font-medium">Tanya AI</h2>
                {overview && overview.conversations.length > 0 && (
                    <DropdownMenu>
                        <DropdownMenuTrigger
                            render={<Button variant="ghost" size="icon-sm" aria-label="Obrolan sebelumnya" />}
                        >
                            <IconHistory />
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end" className="max-h-96 w-72">
                            {overview.conversations.map((summary) => (
                                <DropdownMenuItem
                                    key={summary.id}
                                    className="h-auto py-1.5"
                                    onClick={() => chat.open(summary)}
                                >
                                    <span className="flex min-w-0 flex-col">
                                        <span className="truncate">{summary.title}</span>
                                        <span className="text-xs text-muted-foreground">
                                            {formatDateTime(summary.updated_at)}
                                        </span>
                                    </span>
                                    {summary.id === chat.chat.id && <IconCheck className="ml-auto" />}
                                </DropdownMenuItem>
                            ))}
                            {chat.chat.id && (
                                <>
                                    <DropdownMenuSeparator />
                                    <DropdownMenuItem variant="destructive" onClick={() => setIsRemoving(true)}>
                                        <IconTrash /> Hapus obrolan ini
                                    </DropdownMenuItem>
                                </>
                            )}
                        </DropdownMenuContent>
                    </DropdownMenu>
                )}
                {turns.length > 0 && (
                    <Button variant="ghost" size="icon-sm" aria-label="Obrolan baru" onClick={chat.startOver}>
                        <IconPlus />
                    </Button>
                )}
                <Button variant="ghost" size="icon-sm" aria-label="Tutup obrolan" onClick={onClose}>
                    <IconX />
                </Button>
            </header>
            <div
                className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-lg border bg-background"
                // A chip keeps its clicks to itself, so this has to come first...
                onClickCapture={(event) => {
                    const isLink = event.target instanceof Element && event.target.closest('a[href^="/"]');

                    if (isLink && !window.matchMedia(wide).matches) {
                        onClose();
                    }
                }}
            >
                {overview && !connection && <NotConnected onConnect={() => setSetUp({})} />}
                {connection && (
                    <>
                        {turns.length === 0 ? (
                            <Welcome onAsk={send} />
                        ) : (
                            <MessageScrollerProvider key={chat.opened} autoScroll defaultScrollPosition="last-anchor">
                                <MessageScroller className="flex-1">
                                    <MessageScrollerViewport>
                                        <MessageScrollerContent className="gap-4 p-3">
                                            {turns.map((turn, index) => {
                                                const isLast = index === turns.length - 1;

                                                return (
                                                    <Fragment key={index}>
                                                        <MessageScrollerItem
                                                            messageId={`question-${index}`}
                                                            scrollAnchor
                                                        >
                                                            <ChatQuestion text={turn.question} />
                                                        </MessageScrollerItem>
                                                        <MessageScrollerItem messageId={`answer-${index}`}>
                                                            <ChatAnswer
                                                                turn={turn}
                                                                isAnswering={isLast && chat.isAnswering}
                                                                isSaving={chat.isSaving}
                                                                onSave={(drafts, suggestions) =>
                                                                    void chat.save(index, drafts, suggestions)
                                                                }
                                                                onRetry={
                                                                    isLast ? () => void send(turn.question) : undefined
                                                                }
                                                            />
                                                        </MessageScrollerItem>
                                                    </Fragment>
                                                );
                                            })}
                                        </MessageScrollerContent>
                                    </MessageScrollerViewport>
                                    <MessageScrollerButton />
                                </MessageScroller>
                            </MessageScrollerProvider>
                        )}
                        <ChatComposer
                            isOpen={isOpen}
                            connections={overview!.connections}
                            connection={connection}
                            isAnswering={chat.isAnswering}
                            onPick={chat.setConnectionId}
                            onSetUp={(connection) => setSetUp({ connection })}
                            onSend={send}
                            onStop={chat.stop}
                        />
                    </>
                )}
            </div>
            {setUp && overview && (
                <ConnectionForm
                    connection={setUp.connection}
                    connections={overview.connections}
                    defaultModels={overview.default_models}
                    onClose={() => setSetUp(null)}
                />
            )}
            <AlertDialog open={isRemoving} onOpenChange={setIsRemoving}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>Hapus obrolan ini?</AlertDialogTitle>
                        <AlertDialogDescription>
                            Isi obrolannya hilang. Data yang sudah diterapkan tetap ada.
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel>Batal</AlertDialogCancel>
                        <AlertDialogAction
                            variant="destructive"
                            onClick={() => {
                                setIsRemoving(false);
                                void chat.remove();
                            }}
                        >
                            Hapus
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </aside>
    );
}

/** Shows what can be asked, beginning with the item that is open. */
function Welcome({ onAsk }: { onAsk: (question: string) => void }) {
    const { url } = usePage();
    const { find } = useDirectory();
    const { item } = whereIs(url);
    const name = item && find(item)?.label;
    const about = name && [aboutItem(item, name), `Apa yang ikut kena kalau ${name} mati?`];
    const asked = [...(about || []), ...questions];

    return (
        <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4">
            <div className="mt-auto flex flex-col gap-1">
                <p className="font-medium">Mau tanya apa?</p>
                <p className="text-muted-foreground">
                    Saya bisa membaca inventaris Anda, mengecek langsung ke registry domain, DNS, dan servernya, lalu
                    menyiapkan perubahan untuk Anda setujui. Ngobrol biasa juga boleh.
                </p>
            </div>
            <ul aria-label="Contoh pertanyaan" className="flex flex-col items-start gap-1.5">
                {asked.slice(0, 5).map((question) => (
                    <li key={question} className="max-w-full">
                        <Button
                            variant="outline"
                            size="sm"
                            className="h-auto max-w-full py-1 text-left whitespace-normal"
                            onClick={() => onAsk(question)}
                        >
                            {question}
                        </Button>
                    </li>
                ))}
            </ul>
        </div>
    );
}

function aboutItem({ entity_type }: EntityKey, name: string) {
    switch (entity_type) {
        case 'domain':
            return `Cek ${name} ke registry: terdaftar sejak kapan, habis kapan?`;
        case 'subdomain':
            return `Telusuri ${name} sampai ke aplikasinya`;
        default:
            return `Jelaskan ${name}`;
    }
}

function NotConnected({ onConnect }: { onConnect: () => void }) {
    const { isAdmin } = useRole();
    const { draft } = useChatPanel();

    return (
        <div className="flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center">
            <p className="text-muted-foreground">
                Belum ada AI yang terhubung.{' '}
                {isAdmin
                    ? 'Pakai API key Anda sendiri dari Anthropic, Gemini, atau yang kompatibel dengan OpenAI.'
                    : 'Minta admin untuk menghubungkannya.'}
            </p>
            {isAdmin && (
                <Button size="sm" onClick={onConnect}>
                    Hubungkan AI
                </Button>
            )}
            {draft && (
                <div className="flex w-full flex-col gap-1.5 text-left">
                    <p className="text-xs text-muted-foreground">Pertanyaan Anda belum terkirim</p>
                    <CopyBlock label="Pertanyaan Anda" text={draft.text} />
                </div>
            )}
        </div>
    );
}
