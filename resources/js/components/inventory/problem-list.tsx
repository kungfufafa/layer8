import { IconAlertOctagon, IconAlertTriangle, IconInfoCircle } from '@tabler/icons-react';

import { ProblemAction } from '@/components/inventory/problem-action';
import { useAbilities } from '@/hooks/use-role';
import { describeProblem } from '@/lib/problems';
import type { Problem, Severity } from '@/types/inventory';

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
                            <ProblemAction problem={problem} className="mt-1" />
                        </div>
                    </li>
                );
            })}
        </ul>
    );
}
