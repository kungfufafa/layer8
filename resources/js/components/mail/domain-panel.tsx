import { Link } from '@inertiajs/react';
import { IconWorldWww } from '@tabler/icons-react';
import type { ReactNode } from 'react';

import { Facts, Row } from '@/components/inventory/facts';
import { ProblemList } from '@/components/inventory/problem-list';
import { IssueBadges } from '@/components/mail/issue-badges';
import { RouteSteps } from '@/components/mail/route-steps';
import { SidePanel } from '@/components/side-panel';
import { formatDateTime } from '@/lib/inventory';
import { issuesOf } from '@/lib/mail';
import type { MailDomain } from '@/types/mail';

function Section({ title, children }: { title: string; children: ReactNode }) {
    return (
        <section className="flex flex-col gap-2">
            <h3 className="font-medium">{title}</h3>
            {children}
        </section>
    );
}

const Record = ({ text }: { text: string | null | undefined }) =>
    text ? <code className="font-mono text-xs wrap-anywhere">{text}</code> : 'Belum ada';

/** Where the email of a domain goes, and what gets in its way. */
export function DomainPanel({ domain, onClose }: { domain: MailDomain; onClose: () => void }) {
    const { id, name, route } = domain;
    const issues = issuesOf(domain);

    return (
        <SidePanel
            label={`Email ${name}`}
            onClose={onClose}
            header={
                <>
                    <IconWorldWww className="size-4 shrink-0 text-foreground-secondary" />
                    <Link href={`/domains?item=${id}`} className="truncate font-medium hover:underline">
                        {name}
                    </Link>
                </>
            }
        >
            <div className="flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto p-3">
                {issues.length > 0 ? (
                    <Section title="Yang perlu dibereskan">
                        <ProblemList problems={issues} />
                    </Section>
                ) : (
                    <div>
                        <IssueBadges domain={domain} />
                    </div>
                )}
                {route && (
                    <>
                        <Section title="Rute">
                            <RouteSteps domain={domain} route={route} />
                        </Section>
                        {route.arrivals.length > 0 && (
                            <Facts title="Tanda pengenal email keluar">
                                <Row label="SPF">
                                    <Record text={route.records.spf?.text} />
                                </Row>
                                <Row label="DKIM">
                                    {route.records.dkim.length > 0 ? route.records.dkim.join(', ') : 'Tidak ditemukan'}
                                </Row>
                                <Row label="DMARC">
                                    <Record text={route.records.dmarc} />
                                </Row>
                            </Facts>
                        )}
                        <p className="text-xs text-muted-foreground">
                            Dicek {formatDateTime(route.checked_at)}. DNS yang baru diubah bisa butuh beberapa jam
                            sampai terbaca di sini.
                        </p>
                    </>
                )}
            </div>
        </SidePanel>
    );
}
