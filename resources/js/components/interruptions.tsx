import { Link } from '@inertiajs/react';

import { SeverityIcon } from '@/components/inventory/problem-list';
import { MutedNote } from '@/components/maintenance/muted-note';
import { Button } from '@/components/ui/button';
import { useRole } from '@/hooks/use-role';
import { describeInterruption, keyOfInterruption } from '@/lib/interruptions';
import type { Interruption } from '@/types/interruptions';

/** What keeps Layer8 from staying up to date, above everything that can be old because of it. */
export function Interruptions({ interruptions }: { interruptions: Interruption[] }) {
    const { canOpen } = useRole();

    return (
        <ul aria-label="Data yang mungkin sudah lama" className="divide-y">
            {interruptions.map((interruption) => {
                const { title, hint } = describeInterruption(interruption);
                const key = interruption.kind === 'process' ? interruption.process : interruption.id;

                return (
                    <li key={`${interruption.kind}:${key}`} className="flex gap-2 px-3 py-2.5">
                        <span className="pt-0.5">
                            <SeverityIcon severity="error" />
                        </span>
                        <div className="min-w-0">
                            <p className="wrap-anywhere">{title}</p>
                            <p className="text-xs text-muted-foreground">{hint}</p>
                            <MutedNote subject={keyOfInterruption(interruption)} />
                        </div>
                        {interruption.kind !== 'process' && canOpen('/syncs') && (
                            <Button
                                variant="outline"
                                size="sm"
                                className="ml-auto shrink-0"
                                nativeButton={false}
                                render={<Link href="/syncs" />}
                            >
                                Buka Sinkronisasi
                            </Button>
                        )}
                    </li>
                );
            })}
        </ul>
    );
}
