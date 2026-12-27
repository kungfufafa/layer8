import { usePage, usePoll } from '@inertiajs/react';
import { IconAlertTriangle, IconBrandTelegram, IconHeartbeat, IconMail, IconWebhook } from '@tabler/icons-react';
import { useState } from 'react';

import { ChannelForm } from '@/components/monitors/channel-form';
import { ChannelRow } from '@/components/monitors/channel-row';
import { EmailForm } from '@/components/monitors/email-form';
import { MonitorPanel } from '@/components/monitors/monitor-panel';
import { MonitorsTable } from '@/components/monitors/monitors-table';
import { WebhookForm } from '@/components/monitors/webhook-form';
import { Page, Section, Sections } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import { useConnecting } from '@/hooks/use-connecting';
import { useNow } from '@/hooks/use-now';
import { useRole } from '@/hooks/use-role';
import { formatDateTime, keyOf, zoneName } from '@/lib/inventory';
import { isStale, stateOf } from '@/lib/monitors';
import { queryOf } from '@/lib/navigation';
import type { Channel, WatchedMonitor } from '@/types/monitors';

interface Props {
    monitors: WatchedMonitor[];
    channels: Channel[];
    can_email: boolean;
    checked_at: string | null;
}

export default function Index({ monitors, channels, can_email, checked_at }: Props) {
    const { url } = usePage();
    const [openId, setOpenId] = useState(() => {
        const query = queryOf(url);
        const asked = monitors.find(({ entity }) => entity && keyOf(entity) === query.get('entity'));

        return asked?.id ?? (Number(query.get('monitor')) || null);
    });
    const now = useNow();
    const open = monitors.find(({ id }) => id === openId);
    const closePanel = () => setOpenId(null);

    usePoll(20_000, { only: ['monitors', 'channels', 'checked_at'] });

    return (
        <Page
            icon={IconHeartbeat}
            title="Status"
            panel={open && <MonitorPanel key={open.id} monitor={open} now={now} onClose={closePanel} />}
            onClosePanel={closePanel}
        >
            <Sections isWide>
                <Section title={summarize(monitors)} description={describeCounts(monitors)}>
                    {isStale(checked_at, now) && (
                        <p
                            role="alert"
                            className="flex items-start gap-2 rounded-md bg-tag-orange px-3 py-2 text-tag-orange-foreground"
                        >
                            <IconAlertTriangle className="mt-0.5 size-4 shrink-0" />
                            Pemantauan berhenti sejak {formatDateTime(checked_at!)}, jadi status di bawah mungkin sudah
                            berubah. Layer8 harus terus berjalan untuk bisa memantau.
                        </p>
                    )}
                    <MonitorsTable monitors={monitors} now={now} openId={open?.id} onOpen={setOpenId} />
                </Section>
                <Section
                    title="Notifikasi"
                    description="Dikirim ke Telegram, webhook, atau email saat ada yang mati, nyala lagi, atau SSL-nya hampir habis, juga saat langganan hampir habis, backup gagal atau terlambat, penyimpanan hampir penuh atau tidak bisa dihubungi, tunnel kehilangan sambungan, akun atau server tidak bisa dibaca, atau Layer8 sendiri berhenti bekerja. Kalau satu server mati, pesannya cuma satu. Kalau satu saluran gagal, yang lain tetap dikabari, dan yang gagal dicoba lagi selama kabarnya masih benar."
                >
                    <Channels channels={channels} canEmail={can_email} />
                </Section>
            </Sections>
        </Page>
    );
}

function summarize(monitors: WatchedMonitor[]) {
    const states = monitors.map(stateOf);
    const down = states.filter((state) => state === 'down').length;

    if (down > 0) {
        return `${down} mati`;
    }

    return states.some((state) => state === 'up' || state === 'checking')
        ? 'Tidak ada yang mati'
        : 'Belum ada yang dicek';
}

function describeCounts(monitors: WatchedMonitor[]) {
    const count = (...states: string[]) => monitors.filter((monitor) => states.includes(stateOf(monitor))).length;
    const counts = [
        [count('up', 'checking'), 'nyala'],
        [count('pending'), 'belum pernah nyala'],
        [count('paused'), 'dijeda'],
    ]
        .filter(([count]) => count)
        .map(([count, label]) => `${count} ${label}`);

    return [...counts, 'dicek tiap menit', `jam dalam ${zoneName()}`].join(' · ');
}

function Channels({ channels, canEmail }: { channels: Channel[]; canEmail: boolean }) {
    const [isAddingTelegram, setIsAddingTelegram] = useConnecting('telegram');
    const [adding, setAdding] = useState<'webhook' | 'email' | null>(null);
    const { isAdmin } = useRole();
    const close = () => setAdding(null);

    return (
        <Card>
            <CardContent className="p-0">
                {channels.length > 0 ? (
                    <ul className="divide-y">
                        {channels.map((channel) => (
                            <ChannelRow key={channel.id} channel={channel} channels={channels} canEmail={canEmail} />
                        ))}
                    </ul>
                ) : (
                    <p className="px-4 py-2.5 text-muted-foreground">Belum ada yang dikabari kalau ada masalah</p>
                )}
            </CardContent>
            {isAdmin && (
                <CardFooter className="flex-wrap gap-1 px-2 py-1.5">
                    <Button variant="ghost" size="sm" onClick={() => setIsAddingTelegram(true)}>
                        <IconBrandTelegram /> Tambah Telegram
                    </Button>
                    <Button variant="ghost" size="sm" onClick={() => setAdding('webhook')}>
                        <IconWebhook /> Tambah webhook
                    </Button>
                    <Button variant="ghost" size="sm" onClick={() => setAdding('email')}>
                        <IconMail /> Tambah email
                    </Button>
                </CardFooter>
            )}
            {isAddingTelegram && <ChannelForm channels={channels} onClose={() => setIsAddingTelegram(false)} />}
            {adding === 'webhook' && <WebhookForm channels={channels} onClose={close} />}
            {adding === 'email' && <EmailForm channels={channels} canEmail={canEmail} onClose={close} />}
        </Card>
    );
}
