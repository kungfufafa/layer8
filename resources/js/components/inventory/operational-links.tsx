import { IconBook, IconExternalLink, IconFlame } from '@tabler/icons-react';
import { cn } from 'cn';

import { Button } from '@/components/ui/button';

export function isHttpUrl(value: unknown): value is string {
    return typeof value === 'string' && /^https?:\/\//i.test(value);
}

interface Props {
    runbookUrl?: string | null;
    incidentUrl?: string | null;
    compact?: boolean;
    className?: string;
}

export function OperationalLinks({ runbookUrl, incidentUrl, compact = false, className }: Props) {
    const runbook = isHttpUrl(runbookUrl) ? runbookUrl : null;
    const incident = isHttpUrl(incidentUrl) ? incidentUrl : null;

    if (!runbook && !incident) {
        return null;
    }

    if (compact) {
        return (
            <span className={cn('inline-flex flex-wrap items-center gap-2 text-xs', className)}>
                {runbook && (
                    <a
                        href={runbook}
                        target="_blank"
                        rel="noreferrer"
                        className="inline-flex items-center gap-1 text-primary hover:underline"
                        onClick={(event) => event.stopPropagation()}
                    >
                        <IconBook className="size-3.5 shrink-0" /> Runbook
                        <IconExternalLink className="size-3 shrink-0" />
                    </a>
                )}
                {incident && (
                    <a
                        href={incident}
                        target="_blank"
                        rel="noreferrer"
                        className="inline-flex items-center gap-1 text-primary hover:underline"
                        onClick={(event) => event.stopPropagation()}
                    >
                        <IconFlame className="size-3.5 shrink-0" /> Insiden
                        <IconExternalLink className="size-3 shrink-0" />
                    </a>
                )}
            </span>
        );
    }

    return (
        <span className={cn('inline-flex flex-wrap items-center gap-1.5', className)}>
            {runbook && (
                <Button
                    variant="outline"
                    size="sm"
                    nativeButton={false}
                    render={
                        <a
                            href={runbook}
                            target="_blank"
                            rel="noreferrer"
                            onClick={(event) => event.stopPropagation()}
                        />
                    }
                >
                    <IconExternalLink /> Runbook
                </Button>
            )}
            {incident && (
                <Button
                    variant="outline"
                    size="sm"
                    nativeButton={false}
                    render={
                        <a
                            href={incident}
                            target="_blank"
                            rel="noreferrer"
                            onClick={(event) => event.stopPropagation()}
                        />
                    }
                >
                    <IconExternalLink /> Insiden
                </Button>
            )}
        </span>
    );
}
