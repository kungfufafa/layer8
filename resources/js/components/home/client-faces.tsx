import { Monogram } from '@/components/inventory/entity-icon';
import { useDirectory } from '@/hooks/use-directory';
import type { Listing } from '@/types/inventory';

export function ClientFaces({ clients, limit = 5 }: { clients: number[]; limit?: number }) {
    const { find } = useDirectory();
    const named = clients.flatMap((id) => find({ entity_type: 'client', id }) ?? []);

    if (named.length === 0) {
        return null;
    }

    const names = named.map(({ label }) => label);
    const said =
        names.length > limit
            ? `${names.slice(0, limit).join(', ')}, dan ${names.length - limit} lainnya`
            : names.join(', ');

    return (
        <span className="flex shrink-0 items-center gap-0.5 max-sm:hidden" title={said}>
            <span className="sr-only">Di {said}</span>
            {named.slice(0, limit).map((client: Listing) => (
                <Monogram key={client.id} name={client.label} size="md" />
            ))}
            {named.length > limit && (
                <span aria-hidden className="ml-1 text-xs text-muted-foreground tabular-nums">
                    +{named.length - limit}
                </span>
            )}
        </span>
    );
}
