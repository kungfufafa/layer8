import { IconCheck } from '@tabler/icons-react';
import { cn } from 'cn';

import type { PathPreview, WizardStepKey } from '@/lib/path-wizard';
import { WIZARD_STEPS } from '@/lib/path-wizard';

interface Props {
    stepIndex: number;
    preview: PathPreview;
    errorStepSet: Set<WizardStepKey>;
    onSelect: (index: number) => void;
}

export function StepNav({ stepIndex, preview, errorStepSet, onSelect }: Props) {
    return (
        <nav aria-label="Langkah tambah jalur" className="flex flex-wrap gap-1.5">
            {WIZARD_STEPS.map((step, index) => {
                const isActive = index === stepIndex;
                const hasError = errorStepSet.has(step.key);
                const node = preview.nodes.find((item) => item.step === step.key);
                const isFilled = node?.status === 'existing' || node?.status === 'new';
                const isSkipped = node?.status === 'skipped';

                return (
                    <button
                        key={step.key}
                        type="button"
                        aria-current={isActive ? 'step' : undefined}
                        onClick={() => onSelect(index)}
                        className={cn(
                            'flex cursor-pointer items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs transition-colors',
                            isActive
                                ? 'border-primary bg-primary-subtle font-medium text-foreground'
                                : hasError
                                  ? 'border-destructive bg-background text-destructive hover:bg-accent'
                                  : 'border-border-light bg-background text-muted-foreground hover:bg-accent hover:text-foreground',
                        )}
                    >
                        <span
                            className={cn(
                                'flex size-4 shrink-0 items-center justify-center rounded-full text-2xs font-semibold',
                                hasError
                                    ? 'bg-destructive text-destructive-foreground'
                                    : isActive
                                      ? 'bg-primary text-primary-foreground'
                                      : isFilled
                                        ? 'bg-tag-green text-tag-green-foreground'
                                        : isSkipped
                                          ? 'bg-tag-orange text-tag-orange-foreground'
                                          : 'bg-muted text-muted-foreground',
                            )}
                        >
                            {hasError ? '!' : isFilled && !isActive ? <IconCheck className="size-3" /> : step.number}
                        </span>
                        <span>{step.shortTitle}</span>
                    </button>
                );
            })}
        </nav>
    );
}
