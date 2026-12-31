import { useMemo, useSyncExternalStore } from 'react';

import { useDirectory } from '@/hooks/use-directory';
import { readCookie } from '@/lib/http';
import { keyOf, scopeTest } from '@/lib/inventory';
import type { EntityKey, EntityType } from '@/types/inventory';

/** A cookie, so that the server lists the items of a page within the scope too. */
const cookieName = 'layer8_scope';
const fourHundredDays = 400 * 24 * 60 * 60;
const listeners = new Set<() => void>();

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
    const includes = useMemo(() => scopeTest(listings, find, scope), [listings, find, scope]);

    return { scope, setScope, includes };
}
