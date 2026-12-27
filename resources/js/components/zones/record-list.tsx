import { router } from '@inertiajs/react';
import { IconChevronRight, IconTrash } from '@tabler/icons-react';
import { useState } from 'react';

import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from '@/components/ui/collapsible';
import { Input } from '@/components/ui/input';
import { RecordLine } from '@/components/zones/record-line';
import { useRole } from '@/hooks/use-role';
import { nameOfPlace, purposes } from '@/lib/zones';
import type { ReviewedRecord } from '@/types/zones';

interface Props {
    records: ReviewedRecord[];
    domain: string;
    /** Nothing when the DNS can't be changed from here. */
    onRemove?: (record: ReviewedRecord) => void;
}

/** Everything in the DNS of a domain, with what it's for. */
export function RecordList({ records, domain, onRemove }: Props) {
    const { canEdit: mayEdit, canOpen } = useRole();
    const canEdit = mayEdit && canOpen('/kept-records');
    const [text, setText] = useState('');
    const needle = text.trim().toLowerCase();
    const found = records.filter(({ name, type, content, purpose }) =>
        [name, type, content, purposes[purpose]].some((value) => value.toLowerCase().includes(needle)),
    );
    const forget = ({ kept_id }: ReviewedRecord) =>
        router.delete(`/kept-records/${kept_id}`, { preserveScroll: true, preserveState: true });

    return (
        <Collapsible className="flex flex-col gap-2">
            <CollapsibleTrigger className="group flex items-center gap-1 font-medium">
                <IconChevronRight className="size-4 transition-transform group-data-panel-open:rotate-90" />
                Semua record
                <span className="font-normal text-foreground-light">{records.length}</span>
            </CollapsibleTrigger>
            <CollapsibleContent className="flex flex-col gap-2">
                <Input
                    aria-label="Cari record"
                    placeholder="Cari nama, isi, atau kegunaannya"
                    value={text}
                    onChange={(event) => setText(event.target.value)}
                />
                <ul className="divide-y rounded-md border">
                    {found.map((record) => (
                        <li key={record.key} className="flex items-start gap-2 p-2.5">
                            <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                                <RecordLine record={record} domain={domain} />
                                <p className="flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
                                    {purposes[record.purpose]}
                                    {record.about && ` · ${nameOfPlace(record.about)}`}
                                    {record.kept_id && !canEdit && <Badge variant="green">Dibiarkan</Badge>}
                                    {record.kept_id && canEdit && (
                                        <Badge
                                            variant="green"
                                            title="Klik untuk mengeceknya lagi"
                                            render={<button type="button" onClick={() => forget(record)} />}
                                        >
                                            Dibiarkan
                                        </Badge>
                                    )}
                                </p>
                            </div>
                            {onRemove && record.is_editable && (
                                <Button
                                    variant="ghost"
                                    size="icon-sm"
                                    aria-label={`Hapus ${record.name} ${record.type}`}
                                    onClick={() => onRemove(record)}
                                >
                                    <IconTrash />
                                </Button>
                            )}
                        </li>
                    ))}
                    {found.length === 0 && (
                        <li className="p-2.5 text-xs text-muted-foreground">Tidak ada yang cocok.</li>
                    )}
                </ul>
            </CollapsibleContent>
        </Collapsible>
    );
}
