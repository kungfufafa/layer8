import { usePage } from '@inertiajs/react';
import { useMemo } from 'react';

/**
 * What the person who is logged in may do, to hide what would be refused. The server decides again for
 * every request.
 */
export function useRole() {
    const { user } = usePage().props;
    const role = user?.role ?? 'viewer';
    const closed = user?.closed ?? [];

    return {
        role,
        /** Changing the inventory and what Layer8 finds out about it. */
        canEdit: role !== 'viewer',
        /** Logins, backups, alerts, the AI, settings, people, and changes at providers. */
        isAdmin: role === 'admin',
        /** Whole-installation pages, such as syncs and settings, are closed to someone who sees only some clients. */
        seesEveryClient: user?.sees_every_client ?? false,
        /** Whether a link leads somewhere the person may go, so that none ends at a refusal. */
        canOpen: (href: string) => {
            const path = href.split(/[?#]/)[0];

            return !closed.some((page) => path === page || path.startsWith(`${page}/`));
        },
    };
}

/** What a hint may ask the person to do: change the inventory, or open the syncs. */
export function useAbilities() {
    const { canEdit, canOpen } = useRole();
    const canSync = canOpen('/syncs');

    return useMemo(() => ({ canEdit, canSync }), [canEdit, canSync]);
}
