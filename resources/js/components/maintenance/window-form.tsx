import { useForm } from '@inertiajs/react';
import type { SubmitEvent } from 'react';

import { Choice, FormField } from '@/components/form-field';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import { formatMoment, localValue, momentOf, targetLabel } from '@/lib/maintenance';
import type { MaintenanceWindow, WindowTargets, WindowTargetType } from '@/types/maintenance';

const kinds: Record<WindowTargetType, string> = { client: 'Klien', project: 'Project', compute_node: 'Server' };

interface Props {
    /** The window to change, or nothing to add one. */
    changing?: MaintenanceWindow;
    /** What a link fills in for a new one. */
    suggested?: { target?: string; reason?: string };
    targets: WindowTargets;
    canMuteEverything: boolean;
    longestDays: number;
    onClose: () => void;
}

export function WindowForm({ changing, suggested, targets, canMuteEverything, longestDays, onClose }: Props) {
    const choices: Record<string, string> = {
        ...(canMuteEverything && { everything: 'Semua' }),
        ...Object.fromEntries(
            (Object.keys(kinds) as WindowTargetType[]).flatMap((kind) =>
                targets[kind].map(({ id, label }) => [`${kind}:${id}`, `${kinds[kind]} · ${label}`]),
            ),
        ),
    };
    const hasStarted = changing ? Date.parse(changing.starts_at) <= Date.now() : false;
    const { data, setData, transform, post, put, processing, errors } = useForm(() => ({
        target: suggested?.target && Object.hasOwn(choices, suggested.target) ? suggested.target : '',
        starts_now: !changing,
        starts_at: localValue(changing ? new Date(changing.starts_at) : new Date()),
        ends_at: localValue(changing ? new Date(changing.ends_at) : new Date(Date.now() + 2 * 3_600_000)),
        reason: changing?.reason ?? suggested?.reason ?? '',
    }));
    const starts = momentOf(data.starts_at);
    const ends = momentOf(data.ends_at);

    transform(({ target, starts_now, reason }) => {
        const [kind, id] = target.split(':');
        const idOf = (wanted: WindowTargetType) => (kind === wanted ? Number(id) : null);

        return {
            client_id: idOf('client'),
            project_id: idOf('project'),
            compute_node_id: idOf('compute_node'),
            everything: target === 'everything',
            starts_at: starts_now || hasStarted ? null : (starts?.at.toISOString() ?? null),
            ends_at: ends?.at.toISOString() ?? null,
            reason,
            timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
        };
    });

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        const options = { preserveScroll: true, onSuccess: onClose };

        if (changing) {
            put(`/maintenance-windows/${changing.id}`, options);
        } else {
            post('/maintenance-windows', options);
        }
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false} className="sm:max-w-[480px]">
                <DialogHeader>
                    <DialogTitle>
                        {changing ? `Ubah pemeliharaan ${targetLabel(changing)}` : 'Tambah pemeliharaan'}
                    </DialogTitle>
                    <DialogDescription>
                        Selama itu, peringatan tentang yang dicakupnya tidak dikirim. Setelah selesai, yang masih
                        bermasalah dikabari sekali. Paling lama {longestDays} hari.
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex min-w-0 flex-col gap-4">
                    {!changing && (
                        <FormField
                            id="target"
                            label="Untuk"
                            hint="Server ikut mencakup yang berjalan di atasnya dan situs yang lewat di sana. Yang dibisukan hanya yang boleh Anda ubah."
                            error={targetError(errors)}
                        >
                            <Choice
                                id="target"
                                value={data.target}
                                choices={choices}
                                aria-invalid={Boolean(errors.target)}
                                onChange={(target) => setData('target', target)}
                            />
                        </FormField>
                    )}
                    {!hasStarted && (
                        <FormField
                            id="starts_at"
                            label="Mulai"
                            hint={!data.starts_now && describe(data.starts_at, starts)}
                            error={errors.starts_at}
                        >
                            {!changing && (
                                <label className="flex items-center gap-2">
                                    <Checkbox
                                        checked={data.starts_now}
                                        onCheckedChange={(starts_now) => setData('starts_now', starts_now)}
                                    />
                                    Sekarang
                                </label>
                            )}
                            {!data.starts_now && (
                                <Input
                                    id="starts_at"
                                    type="datetime-local"
                                    value={data.starts_at}
                                    aria-invalid={Boolean(errors.starts_at)}
                                    onChange={(event) => setData('starts_at', event.target.value)}
                                />
                            )}
                        </FormField>
                    )}
                    <FormField id="ends_at" label="Selesai" hint={describe(data.ends_at, ends)} error={errors.ends_at}>
                        <Input
                            id="ends_at"
                            type="datetime-local"
                            value={data.ends_at}
                            aria-invalid={Boolean(errors.ends_at)}
                            onChange={(event) => setData('ends_at', event.target.value)}
                        />
                    </FormField>
                    <FormField id="reason" label="Alasan" error={errors.reason}>
                        <Textarea
                            id="reason"
                            placeholder="Misalnya: ganti disk server database"
                            value={data.reason}
                            aria-invalid={Boolean(errors.reason)}
                            onChange={(event) => setData('reason', event.target.value)}
                        />
                    </FormField>
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing}>
                            {processing ? 'Menyimpan...' : 'Simpan'}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

/** The moment that a field holds, in the reader's time zone, and an hour that the clocks skip. */
function describe(typed: string, moment: ReturnType<typeof momentOf>) {
    if (!moment) {
        return undefined;
    }
    if (moment.isMoved) {
        return `Jam ${typed.slice(11, 16)} tidak ada hari itu karena jamnya dimajukan, jadi dipakai ${formatMoment(moment.at)}.`;
    }

    return formatMoment(moment.at);
}

/** What the server says about the target, under whichever field it names. */
function targetError(errors: Partial<Record<string, string>>) {
    return errors.target ?? errors.client_id ?? errors.project_id ?? errors.compute_node_id;
}
