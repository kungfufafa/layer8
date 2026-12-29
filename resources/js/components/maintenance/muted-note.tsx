import { usePage } from '@inertiajs/react';
import { IconBellOff } from '@tabler/icons-react';

import { formatMoment } from '@/lib/maintenance';

/** Until when alerts about something, or about one of its problems, wait for a maintenance window, from the `muted` prop of the page. */
export function MutedNote({ subject, code = null }: { subject: string; code?: string | null }) {
    const until = usePage().props.muted?.find((mark) => mark.subject === subject && mark.code === code)?.until;

    return (
        until && (
            <p className="flex items-start gap-1 text-xs text-muted-foreground">
                <IconBellOff aria-hidden className="mt-px size-3.5 shrink-0" />
                Dibisukan sampai {formatMoment(new Date(until))}
            </p>
        )
    );
}
