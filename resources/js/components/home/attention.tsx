import { Link } from '@inertiajs/react';
import { IconChevronRight, IconCircleCheck } from '@tabler/icons-react';
import { cn } from 'cn';
import type { ReactNode } from 'react';

import { ClientFaces } from '@/components/home/client-faces';
import { OperationalLinks } from '@/components/inventory/operational-links';
import { ProblemAction } from '@/components/inventory/problem-action';
import { AdminProblems } from '@/components/inventory/problem-list';
import { MutedNote } from '@/components/maintenance/muted-note';
import { Section } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible';
import { useDirectory } from '@/hooks/use-directory';
import { useAbilities } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { keyOf, severities } from '@/lib/inventory';
import { clientsOf, kindsOf, type ProblemKind } from '@/lib/overview';
import { problemsHref } from '@/lib/problem-filter';
import { type Abilities, describeProblem, kindNameOf } from '@/lib/problems';
import type { AdminProblem, Problem } from '@/types/inventory';

/** How many kinds are listed, and how many problems of an open kind, so that the list stays short. */
const SHOWN_KINDS = 6;
const SHOWN_OF_A_KIND = 5;

interface Props {
    /** The errors and warnings in the scope, the most important first. */
    urgent: Problem[];
    apart: AdminProblem[];
    /** How many are only info. */
    infoCount: number;
}

export function Attention({ urgent, apart, infoCount }: Props) {
    const { listings } = useDirectory();
    const { scope } = useScope();
    const kinds = kindsOf(urgent, clientsOf(listings));
    const shown = kinds.slice(0, SHOWN_KINDS);
    const more = [
        kinds.length > shown.length && `${kinds.length - shown.length} jenis masalah lagi`,
        infoCount > 0 && `${infoCount} info`,
    ]
        .filter(Boolean)
        .join(' dan ');

    return (
        <Section
            title="Perlu dibereskan"
            description={
                scope ? `Per jenis masalah, di ${scope.label}.` : 'Per jenis masalah, yang paling penting di atas.'
            }
        >
            <Card>
                <CardContent className="p-0">
                    {apart.length > 0 && <AdminProblems problems={apart} />}
                    {shown.length > 0 ? (
                        <ul className={cn('divide-y', apart.length > 0 && 'border-t')}>
                            {shown.map((kind) => (
                                <li key={kind.code}>
                                    <KindRow kind={kind} showsClients={!scope} />
                                </li>
                            ))}
                        </ul>
                    ) : (
                        apart.length === 0 && (
                            <div className="flex flex-col items-center gap-1 px-4 py-6 text-center">
                                <IconCircleCheck className="size-6 text-tag-green-foreground" />
                                <p className="text-muted-foreground">Tidak ada yang mendesak.</p>
                            </div>
                        )
                    )}
                </CardContent>
                {more && (
                    <CardFooter className="px-3">
                        <Link href="/problems" className="text-primary hover:underline">
                            Lihat {more}
                        </Link>
                    </CardFooter>
                )}
            </Card>
        </Section>
    );
}

function Count({ kind: { severity, problems } }: { kind: ProblemKind }) {
    return (
        <Badge
            variant={severities[severity].color}
            className="min-w-8 justify-center font-medium tabular-nums"
            title={severities[severity].label}
        >
            {problems.length}
            <span className="sr-only">{severities[severity].label}</span>
        </Badge>
    );
}

/** What to do about all of them when that is the same for each, or else which ones they are. */
function hintOf({ problems }: ProblemKind, abilities: Abilities) {
    const hints = new Set(problems.map((problem) => describeProblem(problem, abilities).hint));

    if (hints.size === 1) {
        return [...hints][0];
    }

    const labels = problems.slice(0, 2).map(({ host, label }) => host ?? label);

    return problems.length > 2 ? `${labels.join(', ')}, dan ${problems.length - 2} lainnya` : labels.join(' dan ');
}

function KindRow({ kind, showsClients }: { kind: ProblemKind; showsClients: boolean }) {
    const abilities = useAbilities();
    const faces = showsClients && <ClientFaces clients={kind.clients} />;

    if (kind.problems.length === 1) {
        return <ProblemRow problem={kind.problems[0]} lead={<Count kind={kind} />} trail={faces} />;
    }

    const name = kindNameOf(kind.code);
    const listed = kind.problems.slice(0, SHOWN_OF_A_KIND);

    return (
        <Collapsible>
            <CollapsibleTrigger className="group/kind flex w-full cursor-pointer items-center gap-2 px-3 py-2.5 text-left hover:bg-background-secondary focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring">
                <span className="self-start">
                    <Count kind={kind} />
                </span>
                <span className="min-w-0 flex-1">
                    <span className="block font-medium wrap-anywhere">{name}</span>
                    <span className="block text-xs wrap-anywhere text-muted-foreground">{hintOf(kind, abilities)}</span>
                </span>
                {faces}
                <IconChevronRight
                    aria-hidden
                    className="size-4 shrink-0 text-muted-foreground transition-transform group-aria-expanded/kind:rotate-90 motion-reduce:transition-none"
                />
            </CollapsibleTrigger>
            <CollapsibleContent className="h-(--collapsible-panel-height) overflow-hidden transition-[height] duration-150 ease-out data-ending-style:h-0 data-starting-style:h-0 motion-reduce:transition-none">
                <ul className="divide-y border-t border-border-light bg-background-secondary/50 pl-10">
                    {listed.map((problem) => (
                        <li key={`${keyOf(problem.entity)}:${describeProblem(problem, abilities).title}`}>
                            <ProblemRow problem={problem} />
                        </li>
                    ))}
                </ul>
                {kind.problems.length > listed.length && (
                    <p className="border-t border-border-light py-2 pl-13 text-xs">
                        <Link
                            href={problemsHref({ kind: kind.code, urgent: true })}
                            className="text-primary hover:underline"
                        >
                            Lihat semua {kind.problems.length}
                        </Link>
                    </p>
                )}
            </CollapsibleContent>
        </Collapsible>
    );
}

function ProblemRow({ problem, lead, trail }: { problem: Problem; lead?: ReactNode; trail?: ReactNode }) {
    const { title, hint } = describeProblem(problem, useAbilities());

    return (
        <div className="flex flex-wrap items-center gap-2 px-3 py-2.5">
            {lead && <span className="self-start">{lead}</span>}
            <div className="min-w-0 flex-1 basis-40">
                <p className="wrap-anywhere">{title}</p>
                <p className="text-xs wrap-anywhere text-muted-foreground">{hint}</p>
                <MutedNote subject={keyOf(problem.entity)} code={problem.code} />
                <OperationalLinks
                    runbookUrl={problem.runbook_url}
                    incidentUrl={problem.incident_url}
                    compact
                    className="mt-1"
                />
            </div>
            {trail}
            <ProblemAction problem={problem} className="ml-auto" />
        </div>
    );
}
