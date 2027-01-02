import { useForm } from '@inertiajs/react';
import { IconExternalLink } from '@tabler/icons-react';
import { type SubmitEvent, useState } from 'react';

import { FormField } from '@/components/form-field';
import { ChatFinder } from '@/components/monitors/chat-finder';
import { MessageField } from '@/components/monitors/message-field';
import { PasswordInput } from '@/components/password-input';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { suggestName } from '@/lib/inventory';
import { alertKinds } from '@/lib/monitors';
import type { AlertKind, Channel } from '@/types/monitors';

const kinds = Object.keys(alertKinds) as AlertKind[];
const fieldOf = (kind: AlertKind) => `${kind}_message` as const;

interface Props {
    /** The channel to change, or nothing to add one. */
    channel?: Channel;
    channels: Channel[];
    onClose: () => void;
    /** Once it was saved, which closes the form when nothing else is given. */
    onSaved?: () => void;
}

export function ChannelForm({ channel, channels, onClose, onSaved = onClose }: Props) {
    const [kind, setKind] = useState<AlertKind>('down');
    const { data, setData, post, put, transform, processing, errors, setError, clearErrors } = useForm(() => ({
        name: channel?.name ?? suggestName('Telegram', channels),
        token: '',
        chat_id: channel?.chat_id ?? '',
        topic_id: String(channel?.topic_id ?? ''),
        is_silent: channel?.is_silent ?? false,
        timezone: channel?.timezone ?? Intl.DateTimeFormat().resolvedOptions().timeZone,
        down_message: channel?.down_message ?? alertKinds.down.initial,
        up_message: channel?.up_message ?? alertKinds.up.initial,
        certificate_message: channel?.certificate_message ?? alertKinds.certificate.initial,
        problem_message: channel?.problem_message ?? alertKinds.problem.initial,
    }));
    const isGroup = data.chat_id.startsWith('-') || data.topic_id !== '';
    const topic_id = isGroup && data.topic_id ? Number(data.topic_id) : null;

    transform((input) => ({ ...input, topic_id }));

    const refuse = ({ message, ...others }: Record<string, string>) =>
        setError({ ...others, ...(message && { [fieldOf(kind)]: message }) });

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        const options = {
            preserveScroll: true,
            onSuccess: onSaved,
            onError: (errors: Record<string, string>) =>
                setKind((current) => kinds.find((kind) => errors[fieldOf(kind)]) ?? current),
        };

        if (channel) {
            put(`/notification-channels/${channel.id}`, options);
        } else {
            post('/notification-channels', options);
        }
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false} className="sm:max-w-[480px]">
                <DialogHeader>
                    <DialogTitle>{channel ? `Ubah ${channel.name}` : 'Tambah notifikasi Telegram'}</DialogTitle>
                    <DialogDescription>
                        {channel
                            ? `Sekarang dikirim ke ${channel.chat_name}.`
                            : 'Pesannya dikirim lewat bot milik Anda sendiri. Tokennya disimpan terenkripsi.'}
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex min-w-0 flex-col gap-4">
                    <FormField id="name" label="Nama" error={errors.name}>
                        <Input
                            id="name"
                            autoComplete="off"
                            value={data.name}
                            aria-invalid={Boolean(errors.name)}
                            onChange={(event) => setData('name', event.target.value)}
                        />
                    </FormField>
                    <FormField
                        id="token"
                        label="Token bot"
                        hint={
                            channel
                                ? 'Kosongkan kalau tokennya tidak diganti.'
                                : 'Belum punya bot? Kirim /newbot ke BotFather, lalu tempel token yang diberikan.'
                        }
                        error={errors.token}
                        action={
                            <a
                                href="https://t.me/BotFather"
                                target="_blank"
                                rel="noreferrer"
                                className="inline-flex items-center gap-0.5 text-xs text-primary hover:underline"
                            >
                                Buka BotFather <IconExternalLink className="size-3.5" />
                            </a>
                        }
                    >
                        <PasswordInput
                            id="token"
                            autoComplete="off"
                            placeholder={channel ? 'Tidak berubah' : '123456789:AAE…'}
                            value={data.token}
                            aria-invalid={Boolean(errors.token)}
                            onChange={(event) => {
                                clearErrors('token');
                                setData('token', event.target.value.trim());
                            }}
                        />
                    </FormField>
                    <div className="flex flex-col gap-2">
                        <div className={isGroup ? 'grid grid-cols-[minmax(0,1fr)_7rem] gap-3' : undefined}>
                            <FormField
                                id="chat_id"
                                label="Chat ID"
                                hint="Tekan Start di bot-nya dulu, supaya bot-nya boleh mengirim ke Anda."
                                error={errors.chat_id}
                            >
                                <Input
                                    id="chat_id"
                                    autoComplete="off"
                                    placeholder="123456789"
                                    value={data.chat_id}
                                    aria-invalid={Boolean(errors.chat_id)}
                                    onChange={(event) => setData('chat_id', event.target.value.trim())}
                                />
                            </FormField>
                            {isGroup && (
                                <FormField id="topic_id" label="Topik" hint="Boleh kosong" error={errors.topic_id}>
                                    <Input
                                        id="topic_id"
                                        autoComplete="off"
                                        inputMode="numeric"
                                        value={data.topic_id}
                                        aria-invalid={Boolean(errors.topic_id)}
                                        onChange={(event) => setData('topic_id', event.target.value.replace(/\D/g, ''))}
                                    />
                                </FormField>
                            )}
                        </div>
                        <ChatFinder
                            // What was found belongs to the token that was entered.
                            key={data.token}
                            token={data.token}
                            channelId={channel?.id ?? null}
                            chatId={data.chat_id}
                            topicId={data.topic_id}
                            onChoose={({ id, topic_id }) => {
                                clearErrors('token', 'chat_id', 'topic_id');
                                setData((current) => ({
                                    ...current,
                                    chat_id: String(id),
                                    topic_id: String(topic_id ?? ''),
                                }));
                            }}
                            onRefuse={refuse}
                        />
                    </div>
                    <label className="flex items-start gap-2">
                        <Checkbox
                            className="mt-0.5"
                            checked={data.is_silent}
                            onCheckedChange={(is_silent) => setData('is_silent', is_silent)}
                        />
                        <span>
                            Tanpa suara
                            <span className="block text-xs text-foreground-light">
                                Pesannya tetap masuk, tapi HP-nya tidak berbunyi.
                            </span>
                        </span>
                    </label>
                    <Tabs value={kind} onValueChange={(kind) => setKind(kind as AlertKind)}>
                        <TabsList variant="line">
                            {kinds.map((kind) => (
                                <TabsTrigger key={kind} value={kind}>
                                    {alertKinds[kind].label}
                                </TabsTrigger>
                            ))}
                        </TabsList>
                        {kinds.map((kind) => (
                            <TabsContent key={kind} value={kind} className="pt-2">
                                <MessageField
                                    kind={kind}
                                    value={data[fieldOf(kind)]}
                                    error={errors[fieldOf(kind)]}
                                    onChange={(message) => setData(fieldOf(kind), message)}
                                    chat={{
                                        token: data.token,
                                        notification_channel_id: channel?.id ?? null,
                                        chat_id: data.chat_id,
                                        topic_id,
                                        is_silent: data.is_silent,
                                        timezone: data.timezone,
                                    }}
                                    onRefuse={refuse}
                                />
                            </TabsContent>
                        ))}
                    </Tabs>
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing}>
                            {processing ? 'Menyimpan...' : 'Simpan'}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
