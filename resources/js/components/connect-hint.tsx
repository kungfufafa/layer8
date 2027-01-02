import { Link, usePage } from '@inertiajs/react';

import { useRole } from '@/hooks/use-role';
import { connectLinks, withBack } from '@/lib/navigation';

const actions = { account: 'hubungkan akun penyedianya', server: 'hubungkan servernya' };

/** How an empty page fills by itself. Nothing for anyone but admins, who alone can connect what it takes. */
export function ConnectHint({ source }: { source: keyof typeof actions }) {
    const { url } = usePage();
    const { isAdmin } = useRole();

    return (
        isAdmin && (
            <p>
                Supaya terisi sendiri,{' '}
                <Link href={withBack(connectLinks[source].href, url)} className="text-primary hover:underline">
                    {actions[source]}
                </Link>
                .
            </p>
        )
    );
}
