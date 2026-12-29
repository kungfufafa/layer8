import { Link } from '@inertiajs/react';
import { IconAlertOctagon, IconAlertTriangle, IconInfoCircle } from '@tabler/icons-react';

import { OperationalLinks } from '@/components/inventory/operational-links';
import { ProblemAction } from '@/components/inventory/problem-action';
import { MutedNote } from '@/components/maintenance/muted-note';
import { Button } from '@/components/ui/button';
import { useAbilities } from '@/hooks/use-role';
import { describeAdminProblem, describeProblem } from '@/lib/problems';
import type { AdminProblem, Problem, Severity } from '@/types/inventory';

export function SeverityIcon({ severity }: { severity: Severity }) {
    switch (severity) {
        case 'error':
            return <IconAlertOctagon aria-label="Salah" className="size-4 shrink-0 text-tag-red-foreground" />;
        case 'warning':
            return (
                <IconAlertTriangle aria-label="Perlu dicek" className="size-4 shrink-0 text-tag-orange-foreground" />
            );
        case 'info':
            return <IconInfoCircle aria-label="Info" className="size-4 shrink-0 text-tag-sky-foreground" />;
    }
}

export function ProblemList({ problems }: { problems: Problem[] }) {
    const abilities = useAbilities();

    return (
        <ul className="flex flex-col gap-2">
            {problems.map((problem, index) => {
                const { title, hint } = describeProblem(problem, abilities);

                return (
                    <li key={index} className="flex gap-2">
                        <span className="pt-0.5">
                            <SeverityIcon severity={problem.severity} />
                        </span>
                        <div className="min-w-0">
                            <p className="wrap-break-word">{title}</p>
                            <p className="text-xs text-muted-foreground">{hint}</p>
                            <OperationalLinks
                                runbookUrl={problem.runbook_url}
                                incidentUrl={problem.incident_url}
                                compact
                                className="mt-1"
                            />
                            <ProblemAction problem={problem} className="mt-1" />
                        </div>
                    </li>
                );
            })}
        </ul>
    );
}

/** What is wrong apart from the inventory, which only admins get, above the problems of its items. */
export function AdminProblems({ problems }: { problems: AdminProblem[] }) {
    return (
        <ul aria-label="Di luar inventaris" className="divide-y">
            {problems.map((problem) => {
                const { title, hint } = describeAdminProblem(problem);
                const storage = problem.subject.match(/^backup_destination:(\d+)$/)?.[1];

                return (
                    <li key={`${problem.code}:${problem.subject}`} className="flex items-center gap-2 px-3 py-2.5">
                        <span className="self-start pt-0.5">
                            <SeverityIcon severity={problem.severity} />
                        </span>
                        <div className="min-w-0 flex-1">
                            <p className="wrap-anywhere">{title}</p>
                            <p className="text-xs whitespace-pre-line wrap-anywhere text-muted-foreground">{hint}</p>
                            <MutedNote subject={problem.subject} code={problem.code} />
                        </div>
                        <Button
                            variant="outline"
                            size="sm"
                            className="shrink-0"
                            nativeButton={false}
                            render={<Link href={storage ? `/backup-destinations/${storage}` : '/backups'} />}
                        >
                            {storage ? 'Buka Penyimpanan' : 'Buka Backup'}
                        </Button>
                    </li>
                );
            })}
        </ul>
    );
}
