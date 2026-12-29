import { IconAlertTriangle } from '@tabler/icons-react';
import { cn } from 'cn';

import { TopologyIcon } from '@/components/topology/icons';
import { Badge } from '@/components/ui/badge';
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card';
import { pathStatuses } from '@/lib/inventory';
import type { PathPreview, WizardStepKey } from '@/lib/path-wizard';

const statusStyles = {
    existing: 'bg-tag-green text-tag-green-foreground',
    new: 'bg-tag-blue text-tag-blue-foreground',
    skipped: 'bg-tag-orange text-tag-orange-foreground',
    empty: 'bg-muted text-muted-foreground',
};

const statusBadges = {
    existing: { label: 'Pakai yang ada', variant: 'green' as const },
    new: { label: 'Baru', variant: 'blue' as const },
    skipped: { label: 'Dilewati', variant: 'orange' as const },
    empty: { label: 'Belum diisi', variant: 'gray' as const },
};

interface Props {
    preview: PathPreview;
    activeStep: WizardStepKey;
    errorSteps: Set<WizardStepKey>;
    onSelectStep: (step: WizardStepKey) => void;
}

export function PathPreviewCard({ preview, activeStep, errorSteps, onSelectStep }: Props) {
    const overall = pathStatuses[preview.status];

    return (
        <Card className="lg:sticky lg:top-4">
            <CardHeader className="border-b border-border-light pb-3">
                <div className="flex items-center justify-between gap-2">
                    <CardTitle className="text-sm font-medium">Pratinjau jalur</CardTitle>
                    <Badge variant={overall.color}>{overall.label}</Badge>
                </div>
                <p className="text-xs text-muted-foreground">
                    {preview.newCount > 0 || preview.reusedCount > 0
                        ? `${preview.newCount} baru · ${preview.reusedCount} sudah ada`
                        : 'Isi langkah di samping untuk melihat bentuk jalurnya.'}
                </p>
            </CardHeader>
            <CardContent className="pt-3">
                <ol className="flex flex-col">
                    {preview.nodes.map((node, index) => {
                        const isActive = node.step === activeStep;
                        const hasError = errorSteps.has(node.step);
                        const badge = statusBadges[node.status];

                        return (
                            <li key={`${node.step}-${index}`} className="group relative flex gap-2.5 pb-3.5 last:pb-0">
                                <span className="absolute top-7 bottom-0 left-3 w-px bg-border-strong group-last:hidden" />
                                <span
                                    className={cn(
                                        'z-1 flex size-6 shrink-0 items-center justify-center rounded-md',
                                        hasError ? 'bg-tag-red text-tag-red-foreground' : statusStyles[node.status],
                                    )}
                                >
                                    <TopologyIcon name={node.icon} className="size-3.5" />
                                </span>
                                <button
                                    type="button"
                                    onClick={() => onSelectStep(node.step)}
                                    className={cn(
                                        'flex min-w-0 flex-1 cursor-pointer flex-col gap-0.5 rounded-md border px-2.5 py-1.5 text-left transition-colors',
                                        isActive
                                            ? 'border-primary bg-primary-subtle'
                                            : hasError
                                              ? 'border-destructive bg-background hover:bg-accent'
                                              : node.status === 'empty'
                                                ? 'border-dashed border-border-strong bg-background hover:bg-accent'
                                                : 'border-border-light bg-background hover:bg-accent',
                                    )}
                                >
                                    <span className="flex items-center gap-1.5">
                                        <span className="text-2xs text-foreground-light">{node.kindLabel}</span>
                                        <Badge variant={badge.variant} className="ml-auto h-4 px-1.5 text-2xs">
                                            {badge.label}
                                        </Badge>
                                        {hasError && (
                                            <IconAlertTriangle
                                                aria-label="Ada kesalahan"
                                                className="size-3.5 shrink-0 text-tag-red-foreground"
                                            />
                                        )}
                                    </span>
                                    <span
                                        className={cn(
                                            'truncate text-xs font-medium',
                                            node.status === 'empty' && 'font-normal text-muted-foreground',
                                        )}
                                    >
                                        {node.title}
                                    </span>
                                    {node.detail && (
                                        <span className="truncate font-mono text-2xs text-muted-foreground">
                                            {node.detail}
                                        </span>
                                    )}
                                    {node.note && <span className="text-2xs text-muted-foreground">{node.note}</span>}
                                </button>
                            </li>
                        );
                    })}
                </ol>
            </CardContent>
        </Card>
    );
}
