import { IconExternalLink } from '@tabler/icons-react';

import { CopyBlock } from '@/components/copy-block';

/** How to get a client ID, which Microsoft wants everyone to have for themselves. */
export function MicrosoftSteps({ callback }: { callback: string }) {
    return (
        <div className="flex flex-col gap-2 text-xs text-muted-foreground">
            <p>Microsoft minta tiap pemakai mendaftarkan aplikasinya sendiri. Gratis, dan cuma sekali:</p>
            <ol className="flex list-decimal flex-col gap-1.5 pl-4">
                <li>
                    Di{' '}
                    <a
                        href="https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade"
                        target="_blank"
                        rel="noreferrer"
                        className="inline-flex items-center gap-0.5 text-primary hover:underline"
                    >
                        App registrations <IconExternalLink className="size-3.5" />
                    </a>
                    , buat New registration untuk akun organisasi mana pun dan akun Microsoft pribadi
                </li>
                <li>Pilih platform Web dengan redirect URI di bawah</li>
                <li>Di Certificates &amp; secrets, buat client secret lalu salin Value-nya</li>
            </ol>
            <CopyBlock label="Redirect URI" text={callback} />
        </div>
    );
}
