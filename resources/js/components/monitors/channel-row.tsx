import { router } from '@inertiajs/react';
import {
    IconBrandTelegram,
    IconDotsVertical,
    IconMail,
    IconPencil,
    IconPlayerPause,
    IconPlayerPlay,
    IconSend,
    IconTrash,
    IconWebhook,
} from '@tabler/icons-react';
import { cn } from 'cn';
import { useState } from 'react';

import { ChannelForm } from '@/components/monitors/channel-form';
import { testChannel } from '@/components/monitors/channel-test';
import { EmailForm } from '@/components/monitors/email-form';
import { WebhookForm } from '@/components/monitors/webhook-form';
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
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Status } from '@/components/ui/status';
import { useRole } from '@/hooks/use-role';
import { formatDateTime } from '@/lib/inventory';
import { describeFailure, isFailing } from '@/lib/monitors';
import type { Channel, ChannelKind } from '@/types/monitors';

const kinds = {
    telegram: { icon: IconBrandTelegram, edit: 'Ubah token dan pesan', removed: 'Token dan pesannya' },
    webhook: { icon: IconWebhook, edit: 'Ubah alamat', removed: 'Alamat dan secret-nya' },
    email: { icon: IconMail, edit: 'Ubah alamat email', removed: 'Alamat emailnya' },
} satisfies Record<ChannelKind, { icon: typeof IconMail; edit: string; removed: string }>;

interface Props {
    channel: Channel;
    channels: Channel[];
    canEmail: boolean;
}

export function ChannelRow({ channel, channels, canEmail }: Props) {
    const [action, setAction] = useState<'edit' | 'remove' | null>(null);
    const [testRefusal, setTestRefusal] = useState<string | null>(null);
    const { isAdmin } = useRole();
    const { id, name, kind, chat_name, is_paused, is_silent, failure, sent_at } = channel;
    const { icon: Icon, edit, removed } = kinds[kind];
    const close = () => setAction(null);
    const forms = {
        telegram: <ChannelForm channel={channel} channels={channels} onClose={close} />,
        webhook: <WebhookForm channel={channel} channels={channels} onClose={close} />,
        email: <EmailForm channel={channel} channels={channels} canEmail={canEmail} onClose={close} />,
    };

    const togglePause = () => {
        const url = `/notification-channels/${id}/pause`;
        const options = { preserveScroll: true, only: ['channels'] };

        if (is_paused) {
            router.delete(url, options);
        } else {
            router.post(url, {}, options);
        }
    };

    return (
        <li aria-label={name} className="flex flex-wrap items-center gap-x-3 gap-y-2 py-2.5 pr-2 pl-3">
            <Icon className="size-5 shrink-0 text-foreground-secondary" />
            <div className="min-w-0 flex-1 basis-48">
                <p className="truncate font-medium">{name}</p>
                {failure && (
                    <p
                        className={cn(
                            'text-xs wrap-anywhere',
                            isFailing(channel) ? 'text-destructive' : 'text-muted-foreground',
                        )}
                    >
                        {describeFailure(channel)}
                    </p>
                )}
                {testRefusal && (
                    <p role="alert" className="text-xs wrap-anywhere text-destructive">
                        Tes gagal: {testRefusal}
                    </p>
                )}
                <p className="truncate text-xs text-muted-foreground">
                    {[
                        `Ke ${chat_name}`,
                        is_silent && 'tanpa suara',
                        sent_at ? `terakhir terkirim ${formatDateTime(sent_at)}` : 'belum pernah mengirim',
                    ]
                        .filter(Boolean)
                        .join(' · ')}
                </p>
            </div>
            <div className="ml-auto flex items-center gap-3">
                {is_paused ? (
                    <Status color="gray">Dijeda</Status>
                ) : (
                    <Status color={isFailing(channel) ? 'red' : 'green'}>
                        {isFailing(channel) ? 'Gagal terkirim' : 'Aktif'}
                    </Status>
                )}
                {isAdmin && (
                    <DropdownMenu>
                        <DropdownMenuTrigger
                            render={<Button variant="ghost" size="icon-sm" aria-label={`Atur ${name}`} />}
                        >
                            <IconDotsVertical />
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end" className="w-auto">
                            <DropdownMenuItem onClick={() => setAction('edit')}>
                                <IconPencil /> {edit}
                            </DropdownMenuItem>
                            <DropdownMenuItem
                                onClick={() => {
                                    setTestRefusal(null);
                                    testChannel(id, (errors) => setTestRefusal(Object.values(errors).join(' ')));
                                }}
                            >
                                <IconSend /> Kirim tes
                            </DropdownMenuItem>
                            <DropdownMenuItem onClick={togglePause}>
                                {is_paused ? <IconPlayerPlay /> : <IconPlayerPause />}
                                {is_paused ? 'Lanjutkan' : 'Jeda'}
                            </DropdownMenuItem>
                            <DropdownMenuItem variant="destructive" onClick={() => setAction('remove')}>
                                <IconTrash /> Hapus
                            </DropdownMenuItem>
                        </DropdownMenuContent>
                    </DropdownMenu>
                )}
            </div>
            {action === 'edit' && forms[kind]}
            {action === 'remove' && (
                <AlertDialog open onOpenChange={(isOpen) => !isOpen && close()}>
                    <AlertDialogContent>
                        <AlertDialogHeader>
                            <AlertDialogTitle>Hapus {name}?</AlertDialogTitle>
                            <AlertDialogDescription>
                                {chat_name} tidak dikabari lagi kalau ada masalah. {removed} ikut dihapus dari Layer8.
                            </AlertDialogDescription>
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel>Batal</AlertDialogCancel>
                            <AlertDialogAction
                                variant="destructive"
                                onClick={() =>
                                    router.delete(`/notification-channels/${id}`, {
                                        preserveScroll: true,
                                        onSuccess: close,
                                    })
                                }
                            >
                                Hapus
                            </AlertDialogAction>
                        </AlertDialogFooter>
                    </AlertDialogContent>
                </AlertDialog>
            )}
        </li>
    );
}
