import { IconAlertOctagon, IconAlertTriangle, IconInfoCircle } from '@tabler/icons-react';

import { ApplyDifference } from '@/components/inventory/apply-difference';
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
    return (
        <ul className="flex flex-col gap-2">
            {problems.map((problem, index) => {
                const { title, hint } = describeProblem(problem);

                return (
                    <li key={index} className="flex gap-2">
                        <span className="pt-0.5">
                            <SeverityIcon severity={problem.severity} />
                        </span>
                        <div className="min-w-0">
                            <p className="wrap-break-word">{title}</p>
                            <p className="text-xs text-muted-foreground">{hint}</p>
                            <ApplyDifference problem={problem} className="mt-1" />
                        </div>
                    </li>
                );
            })}
        </ul>
    );
}
