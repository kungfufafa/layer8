import { router, usePage } from '@inertiajs/react';
import { useEffect, useState } from 'react';

import { type Connectable, pathOf, queryOf } from '@/lib/navigation';

/** Whether a form is open, which starts out so when the link to this page asks for it. */
export function useConnecting(what: Connectable) {
    const { url } = usePage();
    const [isAsked] = useState(() => queryOf(url).get('connect') === what);
    const [isConnecting, setIsConnecting] = useState(isAsked);

    // Otherwise the form would open again after going back or reloading...
    useEffect(() => {
        if (isAsked) {
            router.replace({ url: pathOf(url), preserveState: true, preserveScroll: true });
        }
    }, []);

    return [isConnecting, setIsConnecting] as const;
}
