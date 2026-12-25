import { IconArrowBackUp } from '@tabler/icons-react';

import { Button } from '@/components/ui/button';
import { RecordLine } from '@/components/zones/record-line';
import { formatDateTime } from '@/lib/inventory';
import { describeRouting } from '@/lib/zones';
import type { ZoneEdit } from '@/types/zones';

interface Props {
    edits: ZoneEdit[];
    domain: string;
    onUndo?: (edit: ZoneEdit) => void;
}

/** What was changed in the DNS of a domain, latest first. */
export function EditList({ edits, domain, onUndo }: Props) {
    return (
        <section className="flex flex-col gap-2">
            <h3 className="font-medium">Riwayat</h3>
            <ul className="divide-y rounded-md border">
                {edits.map((edit) => (
                    <li key={edit.id} className="flex flex-col gap-1.5 p-2.5">
                        <div className="flex min-h-6 items-center gap-2">
                            <p className="min-w-0 flex-1 text-xs text-muted-foreground">
                                {formatDateTime(edit.changed_at)}
                                {edit.changed_by && ` · ${edit.changed_by}`}
                            </p>
                            {edit.undone_at ? (
                                <span className="text-xs text-muted-foreground">Sudah dikembalikan</span>
                            ) : (
                                onUndo && (
                                    <Button variant="outline" size="sm" onClick={() => onUndo(edit)}>
                                        <IconArrowBackUp /> Kembalikan
                                    </Button>
                                )
                            )}
                        </div>
                        <ul className="flex flex-col gap-1">
                            {edit.removed.map((record, index) => (
                                <li key={`remove-${index}`}>
                                    <RecordLine record={record} domain={domain} change="remove" />
                                </li>
                            ))}
                            {edit.added.map((record, index) => (
                                <li key={`add-${index}`}>
                                    <RecordLine record={record} domain={domain} change="add" />
                                </li>
                            ))}
                            {edit.mail_account_id && (
                                <li className="text-xs text-muted-foreground">{describeRouting(edit.is_mail_local)}</li>
                            )}
                        </ul>
                    </li>
                ))}
            </ul>
        </section>
    );
}
