import { IconCircleCheckFilled, IconSend } from '@tabler/icons-react';
import { useState } from 'react';

import { ChannelForm } from '@/components/monitors/channel-form';
import { ChannelRow } from '@/components/monitors/channel-row';
import { testChannel } from '@/components/monitors/channel-test';
import { EmailForm } from '@/components/monitors/email-form';
import { WebhookForm } from '@/components/monitors/webhook-form';
import { Facts } from '@/components/onboarding/facts';
import { ScreenActions } from '@/components/onboarding/screen';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { connectLinks } from '@/lib/navigation';
import type { Channel, ChannelKind } from '@/types/monitors';

interface Props {
    channels: Channel[];
    canEmail: boolean;
    onDone: () => void;
}

/** Where alerts go, tried out right away, because nobody notices an alert that never came. */
export function AlertsStep({ channels, canEmail, onDone }: Props) {
    const [adding, setAdding] = useState<ChannelKind | null>(null);
    const close = () => setAdding(null);
    const choices = {
        telegram: 'Langsung ke HP Anda, lewat bot milik Anda sendiri. Cara membuat botnya ada di formulirnya.',
        email: canEmail
            ? 'Ke satu alamat atau lebih.'
            : 'Belum bisa dipakai, karena pengaturan MAIL_ di .env belum diisi.',
        webhook: 'Untuk n8n, Zapier, atau sistem Anda sendiri.',
    } satisfies Record<ChannelKind, string>;

    return (
        <>
            {channels.length > 0 && (
                <>
                    <Card>
                        <CardContent className="p-0">
                            <ul className="divide-y">
                                {channels.map((channel) => (
                                    <ChannelRow
                                        key={channel.id}
                                        channel={channel}
                                        channels={channels}
                                        canEmail={canEmail}
                                    />
                                ))}
                            </ul>
                        </CardContent>
                    </Card>
                    {channels.map((channel) => (
                        <Trial key={channel.id} channel={channel} />
                    ))}
                </>
            )}
            <section className="flex flex-col gap-2">
                {channels.length > 0 && (
                    <h2 className="text-xs font-medium text-muted-foreground">Mau dikabari di tempat lain juga?</h2>
                )}
                <Facts
                    label="Tempat dikabari"
                    facts={(Object.keys(choices) as ChannelKind[]).map((kind) => ({
                        icon: connectLinks[kind].icon,
                        title: { telegram: 'Telegram', email: 'Email', webhook: 'Webhook' }[kind],
                        description: choices[kind],
                        action: (
                            <Button
                                variant="outline"
                                size="sm"
                                aria-label={connectLinks[kind].label}
                                disabled={kind === 'email' && !canEmail}
                                onClick={() => setAdding(kind)}
                            >
                                {channels.length > 0 ? 'Tambah' : 'Pilih'}
                            </Button>
                        ),
                    }))}
                />
            </section>
            <ScreenActions>
                {channels.length > 0 ? (
                    <Button onClick={onDone}>Lanjut</Button>
                ) : (
                    <Button variant="outline" onClick={onDone}>
                        Nanti saja
                    </Button>
                )}
            </ScreenActions>
            {adding === 'telegram' && <ChannelForm channels={channels} onClose={close} />}
            {adding === 'email' && <EmailForm channels={channels} canEmail={canEmail} onClose={close} />}
            {adding === 'webhook' && <WebhookForm channels={channels} onClose={close} />}
        </>
    );
}

/** Sends a message to look for, since only the person can tell whether it came in at the right place. */
function Trial({ channel: { id, name, chat_name } }: { channel: Channel }) {
    const [outcome, setOutcome] = useState<'sending' | 'sent' | { refusal: string } | null>(null);

    const send = () => {
        setOutcome('sending');
        testChannel(
            id,
            (errors) => setOutcome({ refusal: Object.values(errors).join(' ') }),
            () => setOutcome('sent'),
        );
    };

    return (
        <div className="flex flex-wrap items-center gap-3">
            <p role="status" className="min-w-0 flex-1 basis-60">
                {outcome === 'sent' ? (
                    <>
                        <IconCircleCheckFilled className="mr-1 inline size-4 text-tag-green-foreground" />
                        Pesan tes sudah dikirim ke {chat_name}. Pastikan sudah masuk, lalu lanjut.
                    </>
                ) : outcome && outcome !== 'sending' ? (
                    <span className="wrap-anywhere text-destructive">
                        Pesannya tidak sampai: {outcome.refusal} Perbaiki lewat menu di baris {name}, lalu coba lagi.
                    </span>
                ) : (
                    `Coba dulu, supaya yakin kabarnya sampai ke ${chat_name}.`
                )}
            </p>
            <Button variant="outline" disabled={outcome === 'sending'} onClick={send}>
                <IconSend /> {outcome === 'sending' ? 'Mengirim...' : outcome ? 'Kirim lagi' : 'Kirim pesan tes'}
            </Button>
        </div>
    );
}
