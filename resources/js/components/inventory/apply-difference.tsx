import { cn } from 'cn';

import { Button } from '@/components/ui/button';
import { actionOf, applyDifferences } from '@/lib/differences';
import type { Problem } from '@/types/inventory';

/** Solves a problem by using what the provider reported. */
export function ApplyDifference({ problem, className }: { problem: Problem; className?: string }) {
    const { code, entity, values } = problem;

    if (code !== 'differs_from_provider') {
        return null;
    }

    return (
        <Button
            variant="outline"
            size="sm"
            className={cn('shrink-0', className)}
            onClick={() => applyDifferences([String(values.key)])}
        >
            {actionOf({ kind: values.field ? 'changed' : 'gone', entity_type: entity.entity_type })}
        </Button>
    );
}
