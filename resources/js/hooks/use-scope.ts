import { useSyncExternalStore } from 'react';

import { useDirectory } from '@/hooks/use-directory';
import { readCookie } from '@/lib/http';
import { keyOf } from '@/lib/inventory';
import type { EntityKey, EntityType } from '@/types/inventory';

/** A cookie, so that the server lists the items of a page within the scope too. */
const cookieName = 'layer8_scope';
const fourHundredDays = 400 * 24 * 60 * 60;
const listeners = new Set<() => void>();
const shared: EntityType[] = ['environment', 'team', 'person'];

function subscribe(listener: () => void) {
    listeners.add(listener);

    return () => listeners.delete(listener);
}

function setScope(scope: EntityKey | null) {
    const value = scope ? keyOf(scope) : '';
    document.cookie = `${cookieName}=${value}; path=/; max-age=${scope ? fourHundredDays : 0}; samesite=lax`;

    listeners.forEach((listener) => listener());
}

/** Narrows every list down to one client or project. */
export function useScope() {
    const { listings, find } = useDirectory();
    const stored = useSyncExternalStore(
        subscribe,
        () => readCookie(cookieName) || null,
        () => null,
    );
    const [entity_type, id] = stored?.split(':') ?? [];
    const scope = stored ? find({ entity_type: entity_type as EntityType, id: Number(id) }) : undefined;

    const projectsOf = (client: number) =>
        listings.filter((listing) => listing.client_id === client).map((listing) => listing.id);

    const includes = (key: EntityKey) => {
        if (!scope || shared.includes(key.entity_type)) {
            return true;
        }

        if (key.entity_type === 'client') {
            return key.id === (scope.entity_type === 'client' ? scope.id : scope.client_id);
        }

        const projects = scope.entity_type === 'project' ? [scope.id] : projectsOf(scope.id);

        return find(key)?.projects.some((project) => projects.includes(project)) ?? false;
    };

    return { scope, setScope, includes };
}
