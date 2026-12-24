import { Link } from '@inertiajs/react';
import { IconCertificate, IconInbox, IconMailForward, IconServer, type Icon as TablerIcon } from '@tabler/icons-react';
import { cn } from 'cn';
import type { ReactNode } from 'react';

import { Unknown } from '@/components/inventory/attributes';
import { formatResponse } from '@/lib/monitors';
import type { MailDomain, MailRoute, MailServer } from '@/types/mail';

interface StepProps {
    icon: TablerIcon;
    kind: string;
    title: ReactNode;
    tone?: 'plain' | 'ok' | 'warning';
    children?: ReactNode;
}

const tones = {
    plain: 'bg-tag-gray text-tag-gray-foreground',
    ok: 'bg-tag-green text-tag-green-foreground',
    warning: 'bg-tag-orange text-tag-orange-foreground',
};

function Step({ icon: Icon, kind, title, tone = 'plain', children }: StepProps) {
    return (
        <li className="group relative flex gap-2 pb-4 last:pb-0">
            <span className="absolute top-7 bottom-1 left-3 w-px bg-border-strong group-last:hidden" />
            <span className={cn('flex size-6 shrink-0 items-center justify-center rounded-md', tones[tone])}>
                <Icon className="size-4" />
            </span>
            <div className="min-w-0 flex-1">
                <div className="flex min-h-6 items-center gap-2">
                    <span className="font-medium wrap-anywhere">{title}</span>
                    <span className="ml-auto shrink-0 text-xs text-foreground-light">{kind}</span>
                </div>
                <div className="flex flex-col gap-0.5 text-xs text-muted-foreground">{children}</div>
            </div>
        </li>
    );
}

function Server({ server: { host, addresses, greeting_ms } }: { server: MailServer }) {
    return (
        <p className="wrap-anywhere">
            <span className="font-mono">{host}</span>
            {addresses.length > 0 &&
                (greeting_ms === null
                    ? ' · tidak menjawab dari Layer8'
                    : ` · menjawab dalam ${formatResponse(greeting_ms)}`)}
        </p>
    );
}

/** The places that look after the email of a domain, in the order that an email depends on them. */
export function RouteSteps({ domain, route }: { domain: MailDomain; route: MailRoute }) {
    const { dns_host, arrivals, mailbox, is_detour, records } = route;
    const isSilent = records.servers.some(({ addresses, greeting_ms }) => addresses.length > 0 && greeting_ms === null);

    return (
        <ol className="flex flex-col">
            <Step icon={IconCertificate} kind="Didaftarkan" title={domain.registrar ?? <Unknown />} />
            <Step icon={IconServer} kind="DNS diatur" title={dns_host ?? <Unknown />}>
                {records.nameservers.length > 0 && (
                    <>
                        <p className="font-mono wrap-anywhere">{records.nameservers.join(', ')}</p>
                        <p>MX dan SPF hanya berlaku kalau diubah di sini, bukan di zone editor lain.</p>
                    </>
                )}
            </Step>
            {arrivals.length > 0 && (
                <Step
                    icon={is_detour ? IconMailForward : IconInbox}
                    kind={is_detour ? 'Email mampir' : 'Email masuk'}
                    title={arrivals.join(', ')}
                    tone={is_detour ? 'warning' : 'ok'}
                >
                    {records.servers.map((server) => (
                        <Server key={server.host} server={server} />
                    ))}
                    {isSilent && <p>Tidak menjawab belum tentu mati. Banyak jaringan memblokir port 25 ke luar.</p>}
                </Step>
            )}
            {arrivals.length > 0 && (is_detour || mailbox !== arrivals[0]) && (
                <Step
                    icon={IconInbox}
                    kind="Email dibaca"
                    title={mailbox ?? <Unknown />}
                    tone={mailbox && !is_detour ? 'ok' : 'plain'}
                >
                    {!mailbox && (
                        <p>
                            DNS tidak bisa menunjukkan kotak suratnya di mana.{' '}
                            <Link href={`/domains?item=${domain.id}&edit`} className="text-primary hover:underline">
                                Isi “Kotak surat di”
                            </Link>{' '}
                            supaya ketahuan kalau emailnya mampir dulu.
                        </p>
                    )}
                </Step>
            )}
        </ol>
    );
}
