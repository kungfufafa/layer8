import { Link } from '@inertiajs/react';
import { cn } from 'cn';

import { Button } from '@/components/ui/button';
import { actionOf, applyDifferences } from '@/lib/differences';
import type { Problem } from '@/types/inventory';

/** What is settled by tidying up the DNS of a domain. */
const inDns = [
    'dns_conflict',
    'dns_leftover',
    'dmarc_missing',
    'mail_split',
    'spf_broken',
    'spf_incomplete',
    'spf_missing',
];

/** Solves a problem where that takes a single step. */
export function ProblemAction({ problem, className }: { problem: Problem; className?: string }) {
    const { code, entity, values } = problem;

    if (inDns.includes(code)) {
        return (
            <Button
                variant="outline"
                size="sm"
                className={cn('shrink-0', className)}
                nativeButton={false}
                render={<Link href={`/zone-checks?domain=${entity.id}`} />}
            >
                Rapikan DNS
            </Button>
        );
    }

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
