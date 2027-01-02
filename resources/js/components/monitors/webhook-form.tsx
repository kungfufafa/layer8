import { useForm } from '@inertiajs/react';
import { type SubmitEvent, useState } from 'react';

import { CopyButton } from '@/components/copy-block';
import { FormField } from '@/components/form-field';
import { ChannelTest } from '@/components/monitors/channel-test';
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
import { suggestName } from '@/lib/inventory';
import type { Channel } from '@/types/monitors';

interface Props {
    /** The channel to change, or nothing to add one. */
    channel?: Channel;
    channels: Channel[];
    onClose: () => void;
    /** Once it was saved, which closes the form when nothing else is given. */
    onSaved?: () => void;
}

function newSecret() {
    const bytes = crypto.getRandomValues(new Uint8Array(24));

    return [...bytes].map((byte) => byte.toString(16).padStart(2, '0')).join('');
}

export function WebhookForm({ channel, channels, onClose, onSaved = onClose }: Props) {
    const { data, setData, post, put, processing, errors, setError, clearErrors } = useForm(() => ({
        kind: 'webhook' as const,
        name: channel?.name ?? suggestName('Webhook', channels),
        timezone: channel?.timezone ?? Intl.DateTimeFormat().resolvedOptions().timeZone,
        url: '',
        secret: channel ? '' : newSecret(),
        remove_secret: false,
    }));

    const [testFailure, setTestFailure] = useState<string | null>(null);

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        const options = { preserveScroll: true, onSuccess: onSaved };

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
                    <DialogTitle>{channel ? `Ubah ${channel.name}` : 'Tambah webhook'}</DialogTitle>
                    <DialogDescription>
                        {channel
                            ? `Sekarang dikirim ke ${channel.chat_name}.`
                            : 'Layer8 mengirim JSON ke alamat ini, misalnya ke n8n. Alamat dan secret-nya disimpan terenkripsi.'}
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
                        id="url"
                        label="Alamat"
                        hint={
                            channel
                                ? 'Kosongkan kalau alamatnya tidak diganti.'
                                : 'Harus diawali http:// atau https://. Pengalihan tidak diikuti.'
                        }
                        error={errors.url}
                    >
                        <Input
                            id="url"
                            type="url"
                            autoComplete="off"
                            placeholder={channel ? `${channel.chat_name}/…` : 'https://n8n.example.com/webhook/…'}
                            value={data.url}
                            aria-invalid={Boolean(errors.url)}
                            onChange={(event) => {
                                clearErrors('url');
                                setTestFailure(null);
                                setData('url', event.target.value.trim());
                            }}
                        />
                    </FormField>
                    <FormField
                        id="secret"
                        label="Secret"
                        hint={
                            channel
                                ? 'Kosongkan kalau secret-nya tidak diganti.'
                                : 'Salin sekarang, karena tidak ditampilkan lagi. Dipakai untuk memeriksa header X-Layer8-Signature.'
                        }
                        error={errors.secret}
                        action={
                            <button
                                type="button"
                                className="text-xs text-primary hover:underline"
                                onClick={() =>
                                    setData((current) => ({ ...current, secret: newSecret(), remove_secret: false }))
                                }
                            >
                                Buat baru
                            </button>
                        }
                    >
                        <div className="flex items-center gap-1">
                            <Input
                                id="secret"
                                autoComplete="off"
                                className="font-mono"
                                placeholder={channel ? 'Tidak berubah' : undefined}
                                value={data.secret}
                                disabled={data.remove_secret}
                                aria-invalid={Boolean(errors.secret)}
                                onChange={(event) => setData('secret', event.target.value.trim())}
                            />
                            <CopyButton label="Salin secret" text={data.secret} />
                        </div>
                    </FormField>
                    {channel && (
                        <label className="flex items-start gap-2">
                            <Checkbox
                                className="mt-0.5"
                                checked={data.remove_secret}
                                onCheckedChange={(remove_secret) =>
                                    setData((current) => ({ ...current, remove_secret, secret: '' }))
                                }
                            />
                            <span>
                                Kirim tanpa tanda tangan
                                <span className="block text-xs text-foreground-light">
                                    Secret-nya dihapus, jadi header X-Layer8-Signature tidak dikirim lagi.
                                </span>
                            </span>
                        </label>
                    )}
                    {testFailure && (
                        <p role="alert" className="text-xs wrap-anywhere text-destructive">
                            {testFailure}
                        </p>
                    )}
                    <DialogFooter className="sm:justify-between">
                        <ChannelTest
                            input={{ ...data, notification_channel_id: channel?.id ?? null }}
                            disabled={!channel && !data.url}
                            onSent={() => setTestFailure(null)}
                            onRefuse={({ test, ...fields }) => {
                                setTestFailure(test ?? null);
                                setError(fields);
                            }}
                        />
                        <div className="flex flex-col-reverse gap-2 sm:flex-row">
                            <Button type="button" variant="outline" onClick={onClose}>
                                Batal
                            </Button>
                            <Button type="submit" disabled={processing}>
                                {processing ? 'Menyimpan...' : 'Simpan'}
                            </Button>
                        </div>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
