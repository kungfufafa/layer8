import { Link } from '@inertiajs/react';
import { IconCircleCheck, IconPlugConnected, IconWorldWww } from '@tabler/icons-react';
import { useState } from 'react';

import { Choice, FormField } from '@/components/form-field';
import { SidePanel } from '@/components/side-panel';
import { Button } from '@/components/ui/button';
import { Skeleton } from '@/components/ui/skeleton';
import { EditDialog, type Plan } from '@/components/zones/edit-dialog';
import { EditList } from '@/components/zones/edit-list';
import { FindingItem } from '@/components/zones/finding-item';
import { RecordList } from '@/components/zones/record-list';
import { useRole } from '@/hooks/use-role';
import { formatDateTime } from '@/lib/inventory';
import { connectLinks } from '@/lib/navigation';
import { describeRouting, idOf, issueKinds, isWhole, nameOfPlace, startWithPlace } from '@/lib/zones';
import type { IssueKind, Zone, ZoneDomain, ZoneFinding, ZoneRecord } from '@/types/zones';

const idsOf = (finding: ZoneFinding) => (isWhole(finding) ? [idOf(finding)] : finding.remove);

/** Whether something can be done about a finding without asking anything first. */
const isReady = (finding: ZoneFinding) => isWhole(finding) || finding.remove.length > 0;

interface Props {
    domain: ZoneDomain;
    /** Nothing while it's loading. */
    zone: Zone | null;
    onChooseMailbox: (place: string) => void;
    onClose: () => void;
}

/** Everything about the DNS of one domain, and what to do about it. */
export function ZonePanel({ domain, zone, onChooseMailbox, onClose }: Props) {
    return (
        <SidePanel
            label={`DNS ${domain.name}`}
            onClose={onClose}
            header={
                <>
                    <IconWorldWww className="size-4 shrink-0 text-foreground-secondary" />
                    <Link href={`/domains?item=${domain.id}`} className="truncate font-medium hover:underline">
                        {domain.name}
                    </Link>
                </>
            }
        >
            {zone ? (
                // What was picked belongs to one state of the DNS...
                <ZoneDetails
                    key={`${zone.review?.checked_at}-${zone.review?.mail.place}-${zone.edits[0]?.id}`}
                    domain={domain}
                    zone={zone}
                    onChooseMailbox={onChooseMailbox}
                />
            ) : (
                <div className="flex flex-col gap-3 p-3">
                    <Skeleton className="h-16" />
                    <Skeleton className="h-40" />
                </div>
            )}
        </SidePanel>
    );
}

function ZoneDetails({ domain, zone, onChooseMailbox }: Omit<Props, 'zone' | 'onClose'> & { zone: Zone }) {
    const { name } = domain;
    const { isAdmin } = useRole();
    const { review, edits } = zone;
    // Only admins may change the DNS at its provider, so for everyone else it reads as if it were not linked.
    const account = isAdmin ? zone.account : null;
    const findings = review?.findings ?? [];
    const [picked, setPicked] = useState(
        () => new Set(findings.filter(({ kind }) => kind !== 'unsure').flatMap(idsOf)),
    );
    const [plan, setPlan] = useState<Plan | null>(null);

    if (!review) {
        return <p className="p-3 text-muted-foreground">DNS domain ini belum dibaca. Klik Cek sekarang.</p>;
    }

    const { mail, records } = review;
    const recordsOf = (keys: string[]) => records.filter(({ key }) => keys.includes(key));
    const pick = (ids: string[], isPicked: boolean) =>
        setPicked((current) => {
            const next = new Set(current);
            ids.forEach((id) => (isPicked ? next.add(id) : next.delete(id)));

            return next;
        });

    const chosen = findings.filter((finding) => idsOf(finding).some((id) => picked.has(id)));
    const whole = chosen.filter(isWhole);
    const keys = chosen.filter((finding) => !isWhole(finding)).flatMap(({ remove }) => remove);
    const single = keys.filter((key) => picked.has(key));
    const count = whole.length + single.length;
    const canEdit = isAdmin && (account !== null || findings.some(({ code }) => code === 'hosting_keeps_mail'));
    const input = { domain_id: domain.id, mailbox: mail.place };

    const tidyUp = () =>
        setPlan({
            title: `Rapikan DNS ${name}?`,
            confirm: 'Rapikan',
            remove: recordsOf([...whole.flatMap(({ remove }) => remove), ...single]),
            add: whole.flatMap(({ add }) => add),
            note: whole.some(({ code }) => code === 'hosting_keeps_mail') ? describeRouting(false) : undefined,
            url: '/zone-edits',
            data: { ...input, fixes: whole.map(({ code }) => code), remove: single },
        });
    const removeOne = (record: ZoneRecord & { key: string }) =>
        setPlan({
            title: 'Hapus record ini?',
            confirm: 'Hapus',
            remove: [record],
            add: [],
            url: '/zone-edits',
            data: { ...input, fixes: [], remove: [record.key] },
        });

    return (
        <>
            <div className="relative flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-3">
                {!zone.account && <NotLinked domain={domain} />}
                {mail.choices.length > 1 && (
                    <FormField
                        id="mailbox"
                        label="Email domain ini dipakai di"
                        hint="MX-nya mengarah ke beberapa tempat, jadi pilih yang kotak suratnya benar-benar dibuka."
                    >
                        <Choice
                            id="mailbox"
                            value={mail.place ?? ''}
                            choices={Object.fromEntries(
                                mail.choices.map((place) => [place, startWithPlace(nameOfPlace(place))]),
                            )}
                            onChange={onChooseMailbox}
                        />
                    </FormField>
                )}
                {findings.length === 0 && (
                    <p className="flex items-center gap-2 text-muted-foreground">
                        <IconCircleCheck className="size-4 shrink-0 text-tag-green-foreground" />
                        Sudah rapi. Tidak ada yang bentrok atau tersisa.
                    </p>
                )}
                {(Object.keys(issueKinds) as IssueKind[]).map((kind) => {
                    const own = findings.filter((finding) => finding.kind === kind);

                    return (
                        own.length > 0 && (
                            <section key={kind} className="flex flex-col gap-2">
                                <div>
                                    <h3 className="font-medium">{issueKinds[kind].label}</h3>
                                    <p className="text-xs text-muted-foreground">{issueKinds[kind].hint}</p>
                                </div>
                                <ul className="divide-y rounded-md border">
                                    {own.map((finding) => (
                                        <FindingItem
                                            key={idOf(finding)}
                                            finding={finding}
                                            domain={name}
                                            home={mail.place}
                                            records={recordsOf(finding.remove)}
                                            picked={
                                                isAdmin && (account || finding.code === 'hosting_keeps_mail')
                                                    ? picked
                                                    : null
                                            }
                                            onPick={pick}
                                        />
                                    ))}
                                </ul>
                            </section>
                        )
                    );
                })}
                <RecordList records={records} domain={name} onRemove={account ? removeOne : undefined} />
                {edits.length > 0 && (
                    <EditList
                        edits={edits}
                        domain={name}
                        onUndo={
                            account
                                ? ({ id, removed, added, mail_account_id, is_mail_local }) =>
                                      setPlan({
                                          title: 'Kembalikan seperti sebelumnya?',
                                          confirm: 'Kembalikan',
                                          remove: added,
                                          add: removed,
                                          note: mail_account_id ? describeRouting(!is_mail_local) : undefined,
                                          url: `/zone-edits/${id}/reversal`,
                                          data: {},
                                      })
                                : undefined
                        }
                    />
                )}
                <p className="text-xs text-muted-foreground">Dibaca {formatDateTime(review.checked_at)}.</p>
            </div>
            {canEdit && findings.some(isReady) && (
                <footer className="flex shrink-0 items-center justify-between gap-2 border-t border-border-light p-2">
                    <span className="pl-1 text-xs text-muted-foreground">{count} dipilih</span>
                    <Button size="sm" disabled={count === 0} onClick={tidyUp}>
                        Rapikan
                    </Button>
                </footer>
            )}
            {plan && (
                <EditDialog
                    plan={plan}
                    domain={name}
                    account={zone.account?.name ?? domain.dns_host ?? 'hosting'}
                    onClose={() => setPlan(null)}
                />
            )}
        </>
    );
}

function NotLinked({ domain: { dns_host } }: { domain: ZoneDomain }) {
    const { isAdmin } = useRole();

    return (
        <div className="flex items-start gap-2.5 rounded-md border bg-background-secondary p-2.5">
            <IconPlugConnected className="mt-0.5 size-4 shrink-0 text-foreground-secondary" />
            <div className="flex min-w-0 flex-col items-start gap-2">
                <p className="text-xs text-muted-foreground">
                    Akun {dns_host ?? 'tempat DNS-nya diatur'} belum terhubung. Yang terbaca cuma nama yang umum, dan
                    perubahannya harus Anda ketik sendiri di sana. Setelah dihubungkan, semuanya terbaca dan cukup
                    diklik.
                </p>
                {isAdmin && (
                    <Button
                        variant="outline"
                        size="sm"
                        nativeButton={false}
                        render={<Link href={connectLinks.account.href} />}
                    >
                        Hubungkan akunnya
                    </Button>
                )}
            </div>
        </div>
    );
}
