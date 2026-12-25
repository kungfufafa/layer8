import { router } from '@inertiajs/react';

import { CopyBlock } from '@/components/copy-block';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { RecordLine } from '@/components/zones/record-line';
import { describeFinding, idOf, isWhole } from '@/lib/zones';
import type { ReviewedRecord, ZoneFinding } from '@/types/zones';

interface Props {
    finding: ZoneFinding;
    domain: string;
    home: string | null;
    /** The records that should go. */
    records: ReviewedRecord[];
    /** The keys of records and the names of findings that were picked, or nothing when they can't be. */
    picked: Set<string> | null;
    /** Whether someone may say that the records are fine as they are. */
    isKeepable: boolean;
    onPick: (ids: string[], isPicked: boolean) => void;
}

/** One thing that is wrong with the DNS of a domain, with what has to change. */
export function FindingItem({ finding, domain, home, records, picked, isKeepable, onPick }: Props) {
    const { title, hint } = describeFinding(finding, home);
    const { add, remove } = finding;
    const ids = isWhole(finding) ? [idOf(finding)] : remove;
    const count = ids.filter((id) => picked?.has(id)).length;
    const isPickable = picked !== null && ids.length > 0;
    const keep = () => router.post('/kept-records', { keys: remove }, { preserveScroll: true, preserveState: true });

    return (
        <li className="flex gap-2.5 p-2.5">
            {isPickable && (
                <Checkbox
                    className="mt-1"
                    aria-label={title}
                    checked={count === ids.length}
                    indeterminate={count > 0 && count < ids.length}
                    onCheckedChange={(isPicked) => onPick(ids, isPicked)}
                />
            )}
            <div className="flex min-w-0 flex-1 flex-col gap-1.5">
                <div className="flex items-start gap-2">
                    <div className="min-w-0 flex-1">
                        <p className="font-medium">{title}</p>
                        <p className="text-xs text-muted-foreground">{hint}</p>
                    </div>
                    {isKeepable && remove.length > 0 && (
                        <Button variant="ghost" size="sm" className="-mt-0.5 -mr-1 shrink-0" onClick={keep}>
                            Biarkan
                        </Button>
                    )}
                </div>
                {(records.length > 0 || add.length > 0) && (
                    <ul className="flex flex-col gap-1">
                        {records.map((record) => (
                            <li key={record.key}>
                                {isPickable && !isWhole(finding) && remove.length > 1 ? (
                                    <label className="flex cursor-pointer items-start gap-2">
                                        <Checkbox
                                            className="mt-[3px]"
                                            checked={picked.has(record.key)}
                                            onCheckedChange={(isPicked) => onPick([record.key], isPicked)}
                                        />
                                        <RecordLine record={record} domain={domain} />
                                    </label>
                                ) : (
                                    <RecordLine record={record} domain={domain} change="remove" />
                                )}
                            </li>
                        ))}
                        {add.map((record) => (
                            <li key={record.content} className="flex flex-col gap-1">
                                <RecordLine record={record} domain={domain} change="add" />
                                {!picked && <CopyBlock label="Isi record" text={record.content} />}
                            </li>
                        ))}
                    </ul>
                )}
            </div>
        </li>
    );
}
