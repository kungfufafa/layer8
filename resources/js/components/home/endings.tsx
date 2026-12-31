import { Link } from '@inertiajs/react';
import { cn } from 'cn';

import { Section } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import { useDirectory } from '@/hooks/use-directory';
import { useNow } from '@/hooks/use-now';
import { useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { formatDaysLeft } from '@/lib/inventory';
import { hrefOf } from '@/lib/navigation';
import { clientsOf, type Ending, monthsOf, toneOf } from '@/lib/overview';

/** A month has room for this many blocks. More are told as a number on top. */
const STACKED = 8;
const SOON = 4;

const shortMonth = new Intl.DateTimeFormat('id', { month: 'short' });
const longMonth = new Intl.DateTimeFormat('id', { month: 'long', year: 'numeric' });

type Tone = ReturnType<typeof toneOf>;

const blocks: Record<Tone, string> = {
    red: 'bg-tag-red-foreground',
    orange: 'bg-tag-orange-foreground',
    green: 'bg-tag-green-foreground/75 dark:bg-tag-green-foreground/50',
};

const toneOrder: Record<Tone, number> = { red: 0, orange: 1, green: 2 };

interface Props {
    /** Those in the scope, the first to end at the top. */
    endings: Ending[];
    hasSubscriptions: boolean;
}

export function Endings({ endings, hasSubscriptions }: Props) {
    return (
        <Section title="Habis setahun ke depan" description="Langganan per bulan habisnya.">
            <Card>
                {endings.length > 0 ? <Calendar endings={endings} /> : <Nothing hasSubscriptions={hasSubscriptions} />}
                <CardFooter className="px-3">
                    <Link href="/renewals" className="text-primary hover:underline">
                        Buka Segera habis
                    </Link>
                </CardFooter>
            </Card>
        </Section>
    );
}

function Calendar({ endings }: { endings: Ending[] }) {
    const now = useNow(60 * 60_000);
    const months = monthsOf(endings, new Date(now));

    return (
        <>
            <CardContent className="@container p-3">
                <ol aria-label="Habis per bulan" className="grid grid-cols-13 gap-0.5 sm:gap-1">
                    {months.map(({ start, endings: ofMonth }) => {
                        const due = ofMonth.filter(({ is_due }) => is_due).length;
                        const stacked = ofMonth.toSorted((a, b) => toneOrder[toneOf(a)] - toneOrder[toneOf(b)]);
                        const hidden = stacked.length > STACKED ? stacked.length - (STACKED - 1) : 0;

                        return (
                            <li
                                key={start.toISOString()}
                                aria-label={`${longMonth.format(start)}: ${ofMonth.length} langganan${due > 0 ? `, ${due} harus diperpanjang sendiri` : ''}`}
                                className="group/month flex min-w-0 flex-col items-stretch gap-1"
                            >
                                <div aria-hidden className="flex h-20 flex-col-reverse gap-0.5 overflow-hidden">
                                    {(hidden ? stacked.slice(0, STACKED - 1) : stacked).map((ending) => (
                                        <span
                                            key={ending.id}
                                            title={`${ending.label}: ${formatDaysLeft(ending.days_left).toLowerCase()}`}
                                            className={cn('h-1.5 shrink-0 rounded-[2px]', blocks[toneOf(ending)])}
                                        />
                                    ))}
                                    {hidden > 0 && (
                                        <span className="text-center text-2xs leading-3 text-muted-foreground tabular-nums">
                                            +{hidden}
                                        </span>
                                    )}
                                </div>
                                <span
                                    aria-hidden
                                    className="flex justify-center text-2xs whitespace-nowrap text-muted-foreground @max-[17rem]:group-even/month:invisible"
                                >
                                    {shortMonth.format(start)}
                                </span>
                            </li>
                        );
                    })}
                </ol>
            </CardContent>
            <Soon endings={endings.slice(0, SOON)} />
        </>
    );
}

const badges: Record<Tone, 'red' | 'orange' | 'gray'> = { red: 'red', orange: 'orange', green: 'gray' };

function Soon({ endings }: { endings: Ending[] }) {
    const { listings, find } = useDirectory();
    const { scope } = useScope();
    const clientsOfItem = clientsOf(listings);

    return (
        <ul aria-label="Yang paling dulu habis" className="divide-y border-t">
            {endings.map((ending) => {
                const key = { entity_type: 'subscription' as const, id: ending.id };
                const [client] = scope ? [] : clientsOfItem(key);

                return (
                    <li key={ending.id} className="flex items-center gap-2 px-3 py-2">
                        <Badge variant={badges[toneOf(ending)]} className="min-w-20 justify-center tabular-nums">
                            {formatDaysLeft(ending.days_left)}
                        </Badge>
                        <Link
                            href={hrefOf(key)}
                            className="min-w-0 flex-1 truncate hover:underline"
                            title={ending.label}
                        >
                            {ending.label}
                        </Link>
                        {client !== undefined && (
                            <span className="max-w-32 shrink-0 truncate text-xs text-muted-foreground">
                                {find({ entity_type: 'client', id: client })?.label}
                            </span>
                        )}
                    </li>
                );
            })}
        </ul>
    );
}

function Nothing({ hasSubscriptions }: { hasSubscriptions: boolean }) {
    const { canEdit } = useRole();

    return (
        <CardContent className="flex flex-col items-center gap-1 px-4 py-6 text-center text-muted-foreground">
            {hasSubscriptions ? (
                <p>Tidak ada langganan yang habis setahun ke depan.</p>
            ) : (
                <>
                    <p>Belum ada langganan yang dicatat.</p>
                    {canEdit && (
                        <Link href="/subscriptions?add" className="text-primary hover:underline">
                            Catat langganan supaya habisnya terpantau
                        </Link>
                    )}
                </>
            )}
        </CardContent>
    );
}
