import { useForm } from '@inertiajs/react';
import { IconAlertTriangle } from '@tabler/icons-react';
import { type SubmitEvent, useState } from 'react';

import { FormField } from '@/components/form-field';
import { ChannelTest } from '@/components/monitors/channel-test';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import { suggestName } from '@/lib/inventory';
import type { Channel } from '@/types/monitors';

interface Props {
    /** The channel to change, or nothing to add one. */
    channel?: Channel;
    channels: Channel[];
    /** Whether the MAIL_ settings are there. */
    canEmail: boolean;
    onClose: () => void;
    /** Once it was saved, which closes the form when nothing else is given. */
    onSaved?: () => void;
}

const addressesIn = (text: string) => text.split(/[\s,;]+/).filter(Boolean);

export function EmailForm({ channel, channels, canEmail, onClose, onSaved = onClose }: Props) {
    const { data, setData, post, put, transform, processing, errors, setError, clearErrors } = useForm(() => ({
        kind: 'email' as const,
        name: channel?.name ?? suggestName('Email', channels),
        timezone: channel?.timezone ?? Intl.DateTimeFormat().resolvedOptions().timeZone,
        addresses: channel?.chat_name.split(', ').join('\n') ?? '',
    }));
    const input = { ...data, addresses: addressesIn(data.addresses) };
    const [testFailure, setTestFailure] = useState<string | null>(null);
    const addressError = Object.entries(errors).find(([field]) => field.startsWith('addresses'))?.[1];

    transform(() => input);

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
                    <DialogTitle>{channel ? `Ubah ${channel.name}` : 'Tambah email'}</DialogTitle>
                    <DialogDescription>
                        Dikirim lewat server SMTP yang juga mengirim link ganti password. Beberapa masalah sekaligus
                        jadi satu email.
                    </DialogDescription>
                </DialogHeader>
                {!canEmail && (
                    <p
                        role="alert"
                        className="flex items-start gap-2 rounded-md bg-tag-orange px-3 py-2 text-tag-orange-foreground"
                    >
                        <IconAlertTriangle className="mt-0.5 size-4 shrink-0" />
                        <span>
                            Layer8 belum bisa mengirim email. Isi <code>MAIL_MAILER</code> dan pengaturan{' '}
                            <code>MAIL_</code> lainnya di <code>.env</code>, lalu nyalakan ulang Layer8. Contohnya ada
                            di README, bagian ganti password.
                        </span>
                    </p>
                )}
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
                        id="addresses"
                        label="Alamat email"
                        hint="Satu alamat per baris, paling banyak 10."
                        error={addressError}
                    >
                        <Textarea
                            id="addresses"
                            rows={3}
                            autoComplete="off"
                            placeholder="ops@example.com"
                            value={data.addresses}
                            aria-invalid={Boolean(addressError)}
                            onChange={(event) => {
                                clearErrors();
                                setTestFailure(null);
                                setData('addresses', event.target.value);
                            }}
                        />
                    </FormField>
                    {testFailure && (
                        <p role="alert" className="text-xs wrap-anywhere text-destructive">
                            {testFailure}
                        </p>
                    )}
                    <DialogFooter className="sm:justify-between">
                        <ChannelTest
                            input={{ ...input, notification_channel_id: channel?.id ?? null }}
                            disabled={!canEmail || input.addresses.length === 0}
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
                            <Button type="submit" disabled={processing || !canEmail}>
                                {processing ? 'Menyimpan...' : 'Simpan'}
                            </Button>
                        </div>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
