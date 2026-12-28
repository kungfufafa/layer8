import { IconExternalLink } from '@tabler/icons-react';
import type { ReactNode } from 'react';

import { CopyBlock } from '@/components/copy-block';

function ConsoleLink({ path, children }: { path: string; children: ReactNode }) {
    return (
        <a
            href={`https://console.cloud.google.com/${path}`}
            target="_blank"
            rel="noreferrer"
            className="inline-flex items-center gap-0.5 text-primary hover:underline"
        >
            {children} <IconExternalLink className="size-3.5" />
        </a>
    );
}

/** How to get a client ID, which Google wants everyone to have for themselves. */
export function GoogleSteps({ callback }: { callback: string }) {
    return (
        <div className="flex flex-col gap-2 text-xs text-muted-foreground">
            <p>Google minta tiap pemakai punya client ID sendiri. Gratis, dan cuma sekali:</p>
            <ol className="flex list-decimal flex-col gap-1.5 pl-4">
                <li>
                    Buat project, lalu aktifkan{' '}
                    <ConsoleLink path="apis/library/drive.googleapis.com">Google Drive API</ConsoleLink>
                </li>
                <li>
                    Di <ConsoleLink path="auth/audience">Audience</ConsoleLink>, pilih External lalu Publish app, supaya
                    loginnya tidak habis tiap 7 hari
                </li>
                <li>
                    Di <ConsoleLink path="auth/clients">Clients</ConsoleLink>, buat client jenis Web application dengan
                    redirect URI ini:
                </li>
            </ol>
            <CopyBlock label="Redirect URI" text={callback} />
        </div>
    );
}
