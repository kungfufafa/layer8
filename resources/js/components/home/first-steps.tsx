import { Link, usePage } from '@inertiajs/react';
import {
    IconCircleCheckFilled,
    IconPencil,
    IconPlugConnected,
    IconTerminal2,
    type Icon as TablerIcon,
} from '@tabler/icons-react';
import { cn } from 'cn';
import type { ReactNode } from 'react';

import { SourceIcon } from '@/components/inventory/source-icon';
import { Section } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { hideSetup } from '@/hooks/use-setup-hidden';
import { connectLinks, withBack } from '@/lib/navigation';
import { sources } from '@/lib/sources';
import type { Source } from '@/types/inventory';

/** Offered by name, so that it's clear what kind of account is meant. */
const examples: Source[] = ['cloudflare', 'hostinger', 'cpanel', 'digitalocean', 'coolify'];

interface Props {
    hasData: boolean;
    /** Whether the map has anything to show. */
    hasMap: boolean;
    /** Whether someone is told when something goes wrong. */
    hasAlerts: boolean;
    /** Whether there is something else to see here, so that this can go. */
    canHide: boolean;
}

/** What has to be done before Layer8 is of use, in order, for someone who never saw it before. */
export function FirstSteps({ hasData, hasMap, hasAlerts, canHide }: Props) {
    const { user } = usePage().props;
    const isNew = !hasData && !hasAlerts;

    return (
        <Section
            title={isNew ? `Selamat datang, ${user?.name}` : 'Tinggal satu langkah lagi'}
            description={
                isNew
                    ? 'Layer8 mencatat domain, server, aplikasi, dan langganan Anda di satu tempat, lalu mengabari kalau ada yang bermasalah. Untuk mulai, cukup dua langkah.'
                    : 'Sesudah ini Layer8 siap dipakai.'
            }
            action={
                canHide && (
                    <Button variant="ghost" size="sm" onClick={hideSetup}>
                        Sembunyikan
                    </Button>
                )
            }
        >
            <Card>
                <CardContent className="p-0">
                    <ol className="@container divide-y">
                        <Step
                            number={1}
                            state={hasData ? 'done' : 'current'}
                            title="Masukkan domain dan server Anda"
                            description={
                                hasData
                                    ? 'Sudah ada isinya. Yang lain bisa ditambahkan kapan saja lewat Tambah.'
                                    : 'Pilih salah satu cara. Cara lainnya bisa ditambahkan kapan saja.'
                            }
                            action={hasMap && <StepLink href="/topology">Lihat petanya</StepLink>}
                        >
                            {!hasData && <Ways />}
                        </Step>
                        <Step
                            number={2}
                            state={hasAlerts ? 'done' : hasData ? 'current' : 'later'}
                            title="Pilih ke mana Layer8 mengabari"
                            description="Anda dikabari saat ada yang mati atau nyala lagi, SSL atau langganan hampir habis, dan backup gagal."
                        >
                            {hasData && !hasAlerts && (
                                <div className="flex flex-wrap gap-2">
                                    <StepLink href={connectLinks.telegram.href} isMain>
                                        <connectLinks.telegram.icon /> Telegram
                                    </StepLink>
                                    <StepLink href={connectLinks.email.href}>
                                        <connectLinks.email.icon /> Email
                                    </StepLink>
                                    <StepLink href={connectLinks.webhook.href}>
                                        <connectLinks.webhook.icon /> Webhook
                                    </StepLink>
                                </div>
                            )}
                        </Step>
                        <Step
                            number={3}
                            state="later"
                            title="Lengkapi kalau perlu"
                            description="Baca isi server lewat SSH, jadwalkan backup, atau hubungkan AI. Boleh dilewati, dan nanti ditawarkan lagi di sini."
                        />
                    </ol>
                </CardContent>
            </Card>
        </Section>
    );
}

interface StepProps {
    number: number;
    state: 'done' | 'current' | 'later';
    title: string;
    description: string;
    action?: ReactNode;
    children?: ReactNode;
}

function Step({ number, state, title, description, action, children }: StepProps) {
    return (
        <li aria-current={state === 'current' ? 'step' : undefined} className="flex gap-3 p-4">
            {state === 'done' ? (
                <IconCircleCheckFilled aria-label="Selesai" className="size-6 shrink-0 text-tag-green-foreground" />
            ) : (
                <span
                    aria-hidden
                    className={cn(
                        'flex size-6 shrink-0 items-center justify-center rounded-full text-xs font-medium tabular-nums',
                        state === 'current' ? 'bg-primary text-primary-foreground' : 'border text-muted-foreground',
                    )}
                >
                    {number}
                </span>
            )}
            <div className="flex min-w-0 flex-1 flex-col gap-4">
                <div className="flex flex-wrap items-center gap-2">
                    <div className="min-w-0 flex-1 basis-60">
                        <h3 className={cn('font-medium', state === 'later' && 'text-foreground-secondary')}>{title}</h3>
                        <p className="text-muted-foreground">{description}</p>
                    </div>
                    {action}
                </div>
                {children}
            </div>
        </li>
    );
}

/** The ways to fill the inventory, the one that takes the least typing first. */
function Ways() {
    return (
        <ul className="grid gap-3 @[56rem]:grid-cols-[3fr_2fr_2fr]">
            <Way
                icon={IconPlugConnected}
                title="Hubungkan akun penyedia"
                isBest
                description="Isi akunnya dibaca sendiri, jadi tidak ada yang perlu diketik. Anda cuma perlu token, dan cara membuatnya ada di formulirnya. Anda pakai yang mana?"
            >
                {examples.map((source) => (
                    <StepLink key={source} href={`${connectLinks.account.href}&source=${source}`}>
                        <SourceIcon source={source} className="size-4" /> {sources[source].label}
                    </StepLink>
                ))}
                <StepLink href={connectLinks.account.href}>
                    {Object.keys(sources).length - examples.length} lainnya
                </StepLink>
            </Way>
            <Way
                icon={IconTerminal2}
                title="Hubungkan server lewat SSH"
                description="Untuk VPS atau server sendiri. Anda menjalankan satu perintah di servernya, lalu aplikasi dan database di dalamnya ikut terbaca."
            >
                <StepLink href={connectLinks.server.href}>Hubungkan server</StepLink>
            </Way>
            <Way
                icon={IconPencil}
                title="Catat sendiri"
                description="Kalau belum mau menghubungkan apa pun. Mulai dari satu alamat web, atau impor dari spreadsheet."
            >
                <StepLink href="/paths/create">Mulai mencatat</StepLink>
                <StepLink href="/imports/create">Impor file</StepLink>
            </Way>
        </ul>
    );
}

interface WayProps {
    icon: TablerIcon;
    title: string;
    description: string;
    isBest?: boolean;
    children: ReactNode;
}

function Way({ icon: Icon, title, description, isBest = false, children }: WayProps) {
    return (
        <li className={cn('flex flex-col gap-3 rounded-lg border bg-background p-3', isBest && 'border-primary')}>
            <div className="flex flex-col gap-1">
                <div className="flex flex-wrap items-center gap-2">
                    <Icon aria-hidden className="size-4 text-foreground-secondary" />
                    <h4 className="font-medium">{title}</h4>
                    {isBest && <Badge variant="blue">Paling cepat</Badge>}
                </div>
                <p className="text-muted-foreground">{description}</p>
            </div>
            <div className="mt-auto flex flex-wrap gap-2">{children}</div>
        </li>
    );
}

/** Leads back here once what it is for is done, to see what comes next. */
function StepLink({ href, isMain = false, children }: { href: string; isMain?: boolean; children: ReactNode }) {
    return (
        <Button
            variant={isMain ? 'default' : 'outline'}
            size="sm"
            nativeButton={false}
            render={<Link href={withBack(href, '/')} />}
        >
            {children}
        </Button>
    );
}
