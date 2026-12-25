import { cn } from 'cn';

import { Badge } from '@/components/ui/badge';
import { shortName } from '@/lib/zones';
import type { ZoneRecord } from '@/types/zones';

interface Props {
    record: ZoneRecord;
    domain: string;
    /** Whether it goes or comes, if it does. */
    change?: 'add' | 'remove';
}

/** A DNS record on one or two lines. */
export function RecordLine({ record: { name, type, content }, domain, change }: Props) {
    return (
        <span className="flex min-w-0 items-start gap-1.5">
            {change && (
                <span
                    className={cn(
                        'w-2 shrink-0 text-center font-mono text-xs leading-5',
                        change === 'add' ? 'text-tag-green-foreground' : 'text-tag-red-foreground',
                    )}
                >
                    <span aria-hidden>{change === 'add' ? '+' : '−'}</span>
                    <span className="sr-only">{change === 'add' ? 'Tambah' : 'Hapus'}</span>
                </span>
            )}
            <Badge className="px-1 text-xs">{type}</Badge>
            <span
                className={cn('min-w-0 font-mono text-xs leading-5 wrap-anywhere', change !== 'add' && 'line-clamp-3')}
                title={content}
            >
                <span className="font-medium">{shortName(name, domain)}</span>{' '}
                <span className="text-muted-foreground">{content}</span>
            </span>
        </span>
    );
}
