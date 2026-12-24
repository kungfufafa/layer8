import { router, usePage } from '@inertiajs/react';
import { useEffect } from 'react';

import { CopyBlock } from '@/components/copy-block';

/** Lets Layer8 in, but only to run commands and copy files: it can't forward ports or open a terminal. */
function commandFor(publicKey: string) {
    return [
        'mkdir -p ~/.ssh && chmod 700 ~/.ssh',
        `printf '\\n%s\\n' 'restrict ${publicKey}' >> ~/.ssh/authorized_keys`,
        'chmod 600 ~/.ssh/authorized_keys',
    ].join(' && ');
}

/** What to run on a server so that Layer8 can get in, on pages with an `ssh_key` to load. */
export function SshKeyCommand() {
    const { ssh_key: key } = usePage().props as { ssh_key?: { public_key: string } };

    useEffect(() => {
        if (!key) {
            router.reload({ only: ['ssh_key'] });
        }
    }, [key]);

    return (
        <>
            <CopyBlock label="Perintah untuk server" text={key && commandFor(key.public_key)} />
            <p className="text-xs text-foreground-light">
                Ini mendaftarkan kunci milik Layer8, jadi password servernya tidak perlu dibagikan.
            </p>
        </>
    );
}
