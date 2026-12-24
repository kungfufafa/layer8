import { usePage, usePoll } from '@inertiajs/react';
import { IconAlertTriangle, IconHeartbeat, IconPlus } from '@tabler/icons-react';
import { useState } from 'react';

import { ChannelForm } from '@/components/monitors/channel-form';
import { ChannelRow } from '@/components/monitors/channel-row';
import { MonitorForm } from '@/components/monitors/monitor-form';
import { MonitorPanel } from '@/components/monitors/monitor-panel';
import { MonitorRow } from '@/components/monitors/monitor-row';
import { Page, Section, Sections } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import { useNow } from '@/hooks/use-now';
import { formatDateTime } from '@/lib/inventory';
import { isStale, sortMonitors, stateOf } from '@/lib/monitors';
import type { Channel, WatchedMonitor } from '@/types/monitors';

interface Props {
    monitors: WatchedMonitor[];
    channels: Channel[];
    checked_at: string | null;
}

export default function Index({ monitors, channels, checked_at }: Props) {
    const { url } = usePage();
    const [openId, setOpenId] = useState(() => Number(new URLSearchParams(url.split('?')[1]).get('monitor')) || null);
    const now = useNow();
    const open = monitors.find(({ id }) => id === openId);
    const closePanel = () => setOpenId(null);

    usePoll(20_000, { only: ['monitors', 'channels', 'checked_at'] });

    return (
        <Page
            icon={IconHeartbeat}
            title="Status"
            parents={[{ label: 'Ringkasan' }]}
            panel={open && <MonitorPanel key={open.id} monitor={open} now={now} onClose={closePanel} />}
            onClosePanel={closePanel}
        >
            <Sections>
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
                    <Monitors monitors={monitors} now={now} onOpen={setOpenId} />
                </Section>
                <Section
                    title="Notifikasi"
                    description="Dikirim ke Telegram saat ada yang mati, nyala lagi, atau SSL-nya hampir habis. Kalau satu server mati, pesannya cuma satu."
                >
                    <Channels channels={channels} />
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

    return [...counts, 'dicek tiap menit'].join(' · ');
}

interface MonitorsProps {
    monitors: WatchedMonitor[];
    now: number;
    onOpen: (id: number) => void;
}

function Monitors({ monitors, now, onOpen }: MonitorsProps) {
    const [isAdding, setIsAdding] = useState(false);

    return (
        <Card>
            <CardContent className="p-0">
                {monitors.length > 0 ? (
                    <ul className="divide-y">
                        {sortMonitors(monitors).map((monitor) => (
                            <MonitorRow
                                key={monitor.id}
                                monitor={monitor}
                                now={now}
                                onOpen={() => onOpen(monitor.id)}
                            />
                        ))}
                    </ul>
                ) : (
                    <p className="px-4 py-2.5 text-muted-foreground">
                        Subdomain yang punya DNS, server yang terhubung, dan database yang di-backup muncul sendiri di
                        sini dalam semenit.
                    </p>
                )}
            </CardContent>
            <CardFooter className="px-2 py-1.5">
                <Button variant="ghost" size="sm" onClick={() => setIsAdding(true)}>
                    <IconPlus /> Pantau alamat lain
                </Button>
            </CardFooter>
            {isAdding && <MonitorForm onClose={() => setIsAdding(false)} />}
        </Card>
    );
}

function Channels({ channels }: { channels: Channel[] }) {
    const [isAdding, setIsAdding] = useState(false);

    return (
        <Card>
            <CardContent className="p-0">
                {channels.length > 0 ? (
                    <ul className="divide-y">
                        {channels.map((channel) => (
                            <ChannelRow key={channel.id} channel={channel} channels={channels} />
                        ))}
                    </ul>
                ) : (
                    <p className="px-4 py-2.5 text-muted-foreground">Belum ada yang dikabari kalau ada yang mati</p>
                )}
            </CardContent>
            <CardFooter className="px-2 py-1.5">
                <Button variant="ghost" size="sm" onClick={() => setIsAdding(true)}>
                    <IconPlus /> Tambah Telegram
                </Button>
            </CardFooter>
            {isAdding && <ChannelForm channels={channels} onClose={() => setIsAdding(false)} />}
        </Card>
    );
}
