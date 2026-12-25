import { cn } from 'cn';

import { EntityChip, EntityChips } from '@/components/inventory/entity-chip';
import { ProblemList } from '@/components/inventory/problem-list';
import { Badge } from '@/components/ui/badge';
import { entities } from '@/lib/entities';
import { pathStatuses, stepKinds, stepNotes } from '@/lib/inventory';
import type { EntityType, StepKind, Trace } from '@/types/inventory';

const stepTypes: Record<StepKind, EntityType> = {
    dns: 'dns_record',
    ip: 'ip',
    hop: 'hop',
    workload: 'workload',
    server: 'compute_node',
    hosting: 'provider',
};

const tones = {
    ok: 'bg-tag-green text-tag-green-foreground',
    unknown: 'bg-tag-orange text-tag-orange-foreground',
    problem: 'bg-tag-red text-tag-red-foreground',
};

export function PathSteps({ trace }: { trace: Trace }) {
    const status = pathStatuses[trace.status];

    return (
        <div className="flex flex-col gap-4">
            <div className="flex items-center gap-2">
                <Badge variant={status.color}>{status.label}</Badge>
                {trace.environment && <span className="text-muted-foreground">{trace.environment}</span>}
            </div>
            <ol className="flex flex-col">
                {trace.steps.map((step, index) => {
                    const Icon = entities[stepTypes[step.kind]].icon;

                    return (
                        <li key={index} className="group relative flex gap-2 pb-4 last:pb-0">
                            <span className="absolute top-7 bottom-1 left-3 w-px bg-border-strong group-last:hidden" />
                            <span
                                className={cn(
                                    'flex size-6 shrink-0 items-center justify-center rounded-md',
                                    tones[step.status],
                                )}
                            >
                                <Icon className="size-4" />
                            </span>
                            <div className="min-w-0 flex-1">
                                <div className="flex min-h-6 items-center gap-2">
                                    {step.entity ? (
                                        <EntityChip entity={step.entity} className="shrink" />
                                    ) : (
                                        <span className="truncate font-medium">{step.label}</span>
                                    )}
                                    <span className="ml-auto shrink-0 text-xs text-foreground-light">
                                        {stepKinds[step.kind]}
                                    </span>
                                </div>
                                {step.detail && (
                                    <p className="truncate font-mono text-xs text-muted-foreground">{step.detail}</p>
                                )}
                                {step.note && <p className="text-xs text-muted-foreground">{stepNotes[step.note]}</p>}
                            </div>
                        </li>
                    );
                })}
            </ol>
            {trace.others.length > 0 && (
                <div className="flex flex-col gap-1.5">
                    <h3 className="text-xs text-muted-foreground">Request juga dibagi ke</h3>
                    <EntityChips entities={trace.others} />
                </div>
            )}
            {trace.data.length > 0 && (
                <div className="flex flex-col gap-1.5">
                    <h3 className="text-xs text-muted-foreground">Data yang dipakai</h3>
                    <EntityChips entities={trace.data} />
                </div>
            )}
            {trace.subscriptions.length > 0 && (
                <div className="flex flex-col gap-1.5">
                    <h3 className="text-xs text-muted-foreground">Mati kalau langganan ini habis</h3>
                    <EntityChips entities={trace.subscriptions} />
                </div>
            )}
            {trace.findings.length > 0 && (
                <div className="flex flex-col gap-1.5">
                    <h3 className="text-xs text-muted-foreground">Yang perlu dibereskan</h3>
                    <ProblemList problems={trace.findings} />
                </div>
            )}
        </div>
    );
}
