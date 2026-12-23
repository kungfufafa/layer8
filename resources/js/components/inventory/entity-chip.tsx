import { Link } from '@inertiajs/react';
import { cn } from 'cn';

import { Badge } from '@/components/ui/badge';
import { useDirectory } from '@/hooks/use-directory';
import { entities } from '@/lib/entities';
import { hrefOf } from '@/lib/navigation';
import type { EntityKey } from '@/types/inventory';

export function EntityChip({ entity, className }: { entity: EntityKey; className?: string }) {
    const { find } = useDirectory();
    const { icon: Icon, label: type } = entities[entity.entity_type];
    const listing = find(entity);
    const label = listing?.label ?? `#${entity.id}`;

    return (
        <Badge
            variant="secondary"
            title={`${type}: ${label}`}
            className={className}
            render={<Link href={hrefOf(entity)} onClick={(event) => event.stopPropagation()} />}
        >
            <Icon />
            <span className={cn('truncate', listing?.lifecycle === 'decommissioned' && 'line-through')}>{label}</span>
        </Badge>
    );
}

export function EntityChips({ entities: keys, limit = keys.length }: { entities: EntityKey[]; limit?: number }) {
    return (
        <span className="flex min-w-0 flex-wrap items-center gap-1">
            {keys.slice(0, limit).map((key) => (
                <EntityChip key={`${key.entity_type}:${key.id}`} entity={key} />
            ))}
            {keys.length > limit && <span className="text-xs text-muted-foreground">+{keys.length - limit}</span>}
        </span>
    );
}
