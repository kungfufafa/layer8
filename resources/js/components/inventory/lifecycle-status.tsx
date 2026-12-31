import { cn } from 'cn';

import { Badge } from '@/components/ui/badge';
import { lifecycles } from '@/lib/inventory';
import type { Lifecycle } from '@/types/inventory';

/** Quiet while an item is in use, which most are, so that the other states stand out. */
export function LifecycleStatus({ lifecycle, className }: { lifecycle: Lifecycle; className?: string }) {
    const { label, color } = lifecycles[lifecycle];

    if (lifecycle === 'active') {
        return (
            <span
                className={cn(
                    'inline-flex h-5 shrink-0 items-center gap-1.5 text-sm whitespace-nowrap text-muted-foreground',
                    className,
                )}
            >
                <span aria-hidden className="size-1.5 rounded-full bg-tag-green-foreground" />
                {label}
            </span>
        );
    }

    return (
        <Badge variant={color} className={className}>
            {label}
        </Badge>
    );
}
