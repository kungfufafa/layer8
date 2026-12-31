import { Link } from '@inertiajs/react';
import { cn } from 'cn';

import { Section } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { useDirectory } from '@/hooks/use-directory';
import { useScope } from '@/hooks/use-scope';
import { entities } from '@/lib/entities';
import { countsOf, recordedOf } from '@/lib/overview';
import { hues, iconOfSection, sections } from '@/lib/sections';
import type { Problem } from '@/types/inventory';

/** What a client or project has in each section, and what is urgent there, each a way into its list. */
export function Recorded({ urgent }: { urgent: Problem[] }) {
    const { listings } = useDirectory();
    const { scope, includes } = useScope();
    const recorded = recordedOf(countsOf(listings, includes, true), urgent);

    if (!scope || recorded.length === 0) {
        return null;
    }

    return (
        <Section title="Yang tercatat" description={`Isi inventaris ${scope.label}, per bagian.`}>
            <ul className="grid grid-cols-[repeat(auto-fill,minmax(15rem,1fr))] gap-2">
                {recorded.map(({ section, counts, tally }) => {
                    const Icon = iconOfSection(section);
                    const { label, hue } = sections[section];
                    const urgentCount = tally.errors + tally.warnings;

                    return (
                        <li key={section} className="min-w-0">
                            <Link
                                href={entities[counts[0][0]].path}
                                className="flex h-full flex-col gap-2 rounded-xl border bg-background-secondary p-3 hover:bg-background-tertiary focus-visible:outline-2 focus-visible:outline-ring"
                            >
                                <span className="flex items-center gap-2">
                                    <span
                                        className={cn(
                                            'flex size-6 items-center justify-center rounded-md',
                                            hues[hue].tile,
                                        )}
                                    >
                                        <Icon aria-hidden className="size-4" />
                                    </span>
                                    <span className="min-w-0 flex-1 truncate font-medium">{label}</span>
                                    {urgentCount > 0 && (
                                        <Badge variant={tally.errors > 0 ? 'red' : 'orange'} className="tabular-nums">
                                            {urgentCount} masalah
                                        </Badge>
                                    )}
                                </span>
                                <span className="text-xs text-muted-foreground">
                                    {counts.map(([type, count]) => `${count} ${entities[type].label}`).join(' · ')}
                                </span>
                            </Link>
                        </li>
                    );
                })}
            </ul>
        </Section>
    );
}
