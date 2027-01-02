import { router, usePage } from '@inertiajs/react';
import { IconBellRinging, IconChecklist, IconLock, IconPlugConnected } from '@tabler/icons-react';

import { AlertsStep } from '@/components/onboarding/alerts-step';
import { CheckStep, type Contents } from '@/components/onboarding/check-step';
import { type Fact, Facts, places } from '@/components/onboarding/facts';
import { FinishButton, Screen, ScreenActions } from '@/components/onboarding/screen';
import { SourceStep } from '@/components/onboarding/source-step';
import { Button } from '@/components/ui/button';
import { hasRecords, useDirectory } from '@/hooks/use-directory';
import { type InstallStep, installSteps, installStepOf, linkToStep } from '@/lib/onboarding';
import type { LinkedAccount, ServerConnection } from '@/types/inventory';
import type { Channel } from '@/types/monitors';

const labels: Record<InstallStep, string> = {
    start: 'Mulai',
    source: 'Sumber',
    check: 'Periksa',
    alerts: 'Notifikasi',
    done: 'Selesai',
};

const stages: Fact[] = [
    {
        icon: IconPlugConnected,
        title: '1. Pilih sumber datanya',
        description:
            'Tempat Anda membeli domain atau menyewa server. Siapkan loginnya, karena Anda membuat token di sana.',
    },
    {
        icon: IconChecklist,
        title: '2. Periksa hasilnya',
        description: 'Anda lihat dulu apa yang ditemukan. Baru dicatat setelah Anda bilang benar.',
    },
    {
        icon: IconBellRinging,
        title: '3. Pilih tempat dikabari',
        description: 'Supaya Anda tahu kalau ada yang mati atau hampir habis, tanpa membuka Layer8.',
    },
];

interface Props {
    accounts: LinkedAccount[];
    contents: Contents[];
    connections: ServerConnection[];
    channels: Channel[];
    can_email: boolean;
}

/** For whoever installed Layer8, from an empty inventory to one that fills itself and says when something is wrong. */
export default function Installing({ accounts, contents, connections, channels, can_email }: Props) {
    const { url, props } = usePage();
    const { listings } = useDirectory();
    const hasData = accounts.length + connections.length > 0 || hasRecords(listings);
    const hasAlerts = channels.length > 0;
    const step = installStepOf(url, { hasData, hasAlerts });
    const goTo = (step: InstallStep) => router.visit(linkToStep(step));
    const screen = {
        steps: installSteps.map((step) => labels[step]),
        current: installSteps.indexOf(step),
    };

    switch (step) {
        case 'start':
            return (
                <Screen
                    {...screen}
                    title={`Selamat datang, ${props.user?.name}`}
                    description="Layer8 mencatat domain, server, aplikasi, dan langganan Anda di satu tempat, lalu mengabari kalau ada yang bermasalah. Menyiapkannya cukup tiga langkah."
                >
                    <Facts label="Tahapannya" facts={stages} />
                    <p className="flex items-start gap-2 text-foreground-secondary">
                        <IconLock className="mt-0.5 size-4 shrink-0" />
                        Menghubungkan akun tidak mengubah isinya. DNS di penyedia baru berubah kalau Anda sendiri yang
                        menerapkannya nanti.
                    </p>
                    <ScreenActions>
                        <Button onClick={() => goTo('source')}>Mulai</Button>
                    </ScreenActions>
                </Screen>
            );
        case 'source':
            return (
                <Screen
                    {...screen}
                    title="Di mana domain atau server Anda?"
                    description="Pilih tempat Anda membeli domain atau menyewa server. Satu dulu, yang lain bisa ditambahkan sesudah ini."
                >
                    <SourceStep accounts={accounts} onConnected={() => goTo('check')} />
                    <ScreenActions>
                        <Button variant="ghost" onClick={() => goTo(hasData ? 'check' : 'start')}>
                            Kembali
                        </Button>
                    </ScreenActions>
                </Screen>
            );
        case 'check':
            return (
                <Screen
                    {...screen}
                    title={accounts.length > 0 ? 'Ini yang ditemukan. Benar milik Anda?' : 'Ini yang sudah tercatat'}
                    description={
                        contents.some(({ is_recorded }) => !is_recorded)
                            ? 'Belum ada yang dicatat. Cocokkan dulu, baru lanjut.'
                            : 'Yang salah bisa diubah atau dihapus kapan saja.'
                    }
                >
                    <CheckStep
                        accounts={accounts}
                        contents={contents}
                        connections={connections}
                        onAddMore={() => goTo('source')}
                        onDone={() => goTo('alerts')}
                    />
                </Screen>
            );
        case 'alerts':
            return (
                <Screen
                    {...screen}
                    title={hasAlerts ? 'Pastikan kabarnya sampai' : 'Ke mana Layer8 harus mengabari?'}
                    description="Anda dikabari saat ada yang mati atau nyala lagi, SSL atau langganan hampir habis, dan backup gagal."
                >
                    <AlertsStep channels={channels} canEmail={can_email} onDone={() => goTo('done')} />
                </Screen>
            );
        case 'done':
            return (
                <Screen
                    {...screen}
                    canSkip={false}
                    title={hasData && hasAlerts ? 'Layer8 siap dipakai' : 'Cukup untuk sekarang'}
                    description={
                        hasData
                            ? 'Akun dan server yang terhubung dibaca lagi tiap jam, dan semua subdomain dicek tiap menit.'
                            : 'Belum ada yang tercatat. Beranda akan mengingatkan langkah yang belum selesai.'
                    }
                >
                    {!hasAlerts && (
                        <Facts
                            label="Yang belum selesai"
                            facts={[
                                {
                                    icon: IconBellRinging,
                                    title: 'Belum ada tempat dikabari',
                                    description: 'Kalau ada yang mati, Anda baru tahu saat membuka Layer8.',
                                    action: (
                                        <Button variant="outline" size="sm" onClick={() => goTo('alerts')}>
                                            Pilih sekarang
                                        </Button>
                                    ),
                                },
                            ]}
                        />
                    )}
                    <section className="flex flex-col gap-2">
                        <h2 className="text-xs font-medium text-muted-foreground">Mulai dari sini</h2>
                        <Facts label="Mulai dari sini" facts={places} />
                    </section>
                    <ScreenActions>
                        <FinishButton>Buka Beranda</FinishButton>
                    </ScreenActions>
                </Screen>
            );
    }
}
