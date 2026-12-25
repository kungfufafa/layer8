import { Link, usePage } from '@inertiajs/react';
import { cn } from 'cn';

import { Button } from '@/components/ui/button';
import { actionOf, applyDifferences } from '@/lib/differences';
import { hrefOf, pathOf, whereIs } from '@/lib/navigation';
import { nextStepOf } from '@/lib/problems';
import type { Problem } from '@/types/inventory';

/** The pages with a list of problems, where people go on with the next one. */
const lists = ['/', '/problems'];

/** Solves a problem right away where that takes a single step, or leads to where it's solved. */
export function ProblemAction({ problem, className }: { problem: Problem; className?: string }) {
    const { url } = usePage();
    const { code, entity, values } = problem;

    if (code === 'differs_from_provider') {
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

    const { label, href } = nextStepOf(problem);
    const path = pathOf(url);
    const { item } = whereIs(url);
    const isOpen = item?.id === entity.id && item.entity_type === entity.entity_type;

    if (isOpen && href === hrefOf(entity)) {
        return null;
    }

    const back = lists.includes(path) ? `${href.includes('?') ? '&' : '?'}back=${path}` : '';

    return (
        <Button
            variant="outline"
            size="sm"
            className={cn('shrink-0', className)}
            nativeButton={false}
            render={<Link href={`${href}${back}`} />}
        >
            {label}
        </Button>
    );
}
