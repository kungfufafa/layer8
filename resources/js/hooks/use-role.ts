import { usePage } from '@inertiajs/react';

/**
 * What the person who is logged in may do, to hide what would be refused. The server decides again for
 * every request.
 */
export function useRole() {
    const role = usePage().props.user?.role ?? 'viewer';

    return {
        role,
        /** Changing the inventory and what Layer8 finds out about it. */
        canEdit: role !== 'viewer',
        /** Logins, backups, alerts, the AI, settings, people, and changes at providers. */
        isAdmin: role === 'admin',
    };
}
