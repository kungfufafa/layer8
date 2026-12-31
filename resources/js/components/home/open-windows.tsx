import { Link } from '@inertiajs/react';
import { IconTool } from '@tabler/icons-react';

import { Section } from '@/components/page';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import { useScope } from '@/hooks/use-scope';
import { formatMoment, targetLabel } from '@/lib/maintenance';
import type { MaintenanceWindow } from '@/types/maintenance';

/**
 * The maintenance windows that mute alerts now, in the scope that is chosen. One for what the reader doesn't see is
 * in every scope.
 */
export function OpenWindows({ windows }: { windows: MaintenanceWindow[] }) {
    const { includes } = useScope();
    const isInScope = ({ target }: MaintenanceWindow) =>
        target?.id == null || includes({ entity_type: target.entity_type, id: target.id });
    const shown = windows.filter(isInScope);

    return (
        shown.length > 0 && (
            <Section
                title="Pemeliharaan berjalan"
                description="Peringatan untuk yang dicakupnya ditahan sampai selesai."
            >
                <Card>
                    <CardContent className="p-0">
                        <ul className="divide-y">
                            {shown.map((window) => (
                                <li key={window.id} className="flex gap-2 px-3 py-2.5">
                                    <IconTool aria-hidden className="mt-0.5 size-4 shrink-0 text-muted-foreground" />
                                    <div className="min-w-0">
                                        <p className="wrap-anywhere">{targetLabel(window)}</p>
                                        <p className="text-xs text-muted-foreground">
                                            Sampai {formatMoment(new Date(window.ends_at))}
                                        </p>
                                    </div>
                                </li>
                            ))}
                        </ul>
                    </CardContent>
                    <CardFooter className="px-3">
                        <Link href="/maintenance-windows" className="text-primary hover:underline">
                            Buka Pemeliharaan
                        </Link>
                    </CardFooter>
                </Card>
            </Section>
        )
    );
}
