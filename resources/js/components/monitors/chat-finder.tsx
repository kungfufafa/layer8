import { useHttp } from '@inertiajs/react';
import { IconCheck, IconSearch } from '@tabler/icons-react';
import { toast } from 'sonner';

import { Button } from '@/components/ui/button';
import type { KnownChat } from '@/types/monitors';

interface Props {
    token: string;
    /** The channel whose token is used if none was entered. */
    channelId: number | null;
    chatId: string;
    topicId: string;
    onChoose: (chat: KnownChat) => void;
    onRefuse: (errors: Record<string, string>) => void;
}

/** Finds the chats where someone wrote to the bot, so that nobody has to look up an ID. */
export function ChatFinder({ token, channelId, chatId, topicId, onChoose, onRefuse }: Props) {
    const { response, processing, transform, post } = useHttp<
        { token: string; notification_channel_id: number | null },
        KnownChat[]
    >({ token: '', notification_channel_id: null });

    transform(() => ({ token, notification_channel_id: channelId }));

    const find = async () => {
        try {
            await post('/telegram-chats', {
                onSuccess: (chats) => chats.length === 1 && onChoose(chats[0]),
                onError: (errors) => onRefuse(errors as Record<string, string>),
            });
        } catch {
            toast.error('Pencarian gagal. Coba lagi.');
        }
    };

    return (
        <div className="flex flex-col items-start gap-2">
            <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={processing || (!token && channelId === null)}
                onClick={find}
            >
                <IconSearch /> {processing ? 'Mencari...' : 'Cari otomatis'}
            </Button>
            {response?.length === 0 && (
                <p className="text-xs text-muted-foreground">
                    Belum ketemu. Kirim pesan apa saja ke bot-nya di Telegram, atau masukkan bot-nya ke grup lalu kirim{' '}
                    <code className="font-mono">/start</code> di sana. Setelah itu cari lagi.
                </p>
            )}
            {response && response.length > 0 && (
                <ul className="flex w-full flex-col divide-y rounded-md border">
                    {response.map((chat) => {
                        const isChosen = String(chat.id) === chatId && String(chat.topic_id ?? '') === topicId;

                        return (
                            <li key={`${chat.id}:${chat.topic_id}`}>
                                <button
                                    type="button"
                                    aria-pressed={isChosen}
                                    className="flex w-full items-center gap-2 px-2.5 py-1.5 text-left hover:bg-accent"
                                    onClick={() => onChoose(chat)}
                                >
                                    <span className="min-w-0 truncate">{chat.name}</span>
                                    <span className="shrink-0 text-xs text-muted-foreground">
                                        {chat.id}
                                        {chat.topic_id !== null && ` · topik ${chat.topic_id}`}
                                    </span>
                                    {isChosen && <IconCheck className="ml-auto size-4 shrink-0 text-primary" />}
                                </button>
                            </li>
                        );
                    })}
                </ul>
            )}
        </div>
    );
}
