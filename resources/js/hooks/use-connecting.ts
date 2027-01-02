import { router, usePage } from '@inertiajs/react';
import { useEffect, useState } from 'react';

import { useBackLink } from '@/hooks/use-back-link';
import { useRole } from '@/hooks/use-role';
import { type Connectable, pathOf, queryOf } from '@/lib/navigation';

/**
 * Whether a form is open, which starts out so when the link to this page asks for it. Only admins connect things.
 * The last function closes it once something was connected, and leads back to where the person came from.
 */
export function useConnecting(what: Connectable) {
    const { url } = usePage();
    const { isAdmin } = useRole();
    const back = useBackLink();
    const [isAsked] = useState(() => isAdmin && queryOf(url).get('connect') === what);
    const [isConnecting, setIsConnecting] = useState(isAsked);

    // Otherwise the form would open again after going back or reloading...
    useEffect(() => {
        if (isAsked) {
            router.replace({ url: pathOf(url), preserveState: true, preserveScroll: true });
        }
    }, []);

    const finish = () => {
        setIsConnecting(false);

        if (back) {
            router.visit(back.href);
        }
    };

    return [isConnecting, setIsConnecting, finish] as const;
}
