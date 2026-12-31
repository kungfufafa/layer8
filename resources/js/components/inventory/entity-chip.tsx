import { Link } from '@inertiajs/react';
import { IconLock } from '@tabler/icons-react';
import { cn } from 'cn';

import { EntityIcon } from '@/components/inventory/entity-icon';
import { Badge } from '@/components/ui/badge';
import { useDirectory } from '@/hooks/use-directory';
import { useRole } from '@/hooks/use-role';
import { entities } from '@/lib/entities';
import { hiddenLabel } from '@/lib/inventory';
import { hrefOf } from '@/lib/navigation';
import type { EntityKey } from '@/types/inventory';

export function EntityChip({ entity, className }: { entity: EntityKey; className?: string }) {
    const { find } = useDirectory();
    const { seesEveryClient } = useRole();
    const { label: type } = entities[entity.entity_type];
    const listing = find(entity);
    const label = listing?.label ?? `#${entity.id}`;

    if (!listing && !seesEveryClient) {
        return <HiddenChip className={className} />;
    }

    return (
        <Badge
            variant="secondary"
            title={`${type}: ${label}`}
            className={className}
            render={<Link href={hrefOf(entity)} onClick={(event) => event.stopPropagation()} />}
        >
            <EntityIcon type={entity.entity_type} label={listing?.label} />
            <span className={cn('truncate', listing?.lifecycle === 'decommissioned' && 'line-through')}>{label}</span>
        </Badge>
    );
}

/** Items of another client that an item of the person's points at, which they may not open. */
export function HiddenChip({ count = 1, className }: { count?: number; className?: string }) {
    return (
        <Badge variant="secondary" className={className}>
            <IconLock />
            <span className="truncate">{count > 1 ? `${count} item klien lain` : hiddenLabel}</span>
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
