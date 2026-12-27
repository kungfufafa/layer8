import { usePage } from '@inertiajs/react';
import { IconBellOff } from '@tabler/icons-react';

import { formatMoment } from '@/lib/maintenance';

/** Until when alerts about something wait for a maintenance window, from the `muted` prop of the page. */
export function MutedNote({ subject }: { subject: string }) {
    const until = usePage().props.muted?.[subject];

    return (
        until && (
            <p className="flex items-start gap-1 text-xs text-muted-foreground">
                <IconBellOff aria-hidden className="mt-px size-3.5 shrink-0" />
                Dibisukan sampai {formatMoment(new Date(until))}
            </p>
        )
    );
}
