import { useForm } from '@inertiajs/react';
import type { SubmitEvent } from 'react';

import { defaultSchedule, ScheduleFields } from '@/components/backups/schedule-fields';
import { Choice, FormField } from '@/components/form-field';
import { Button } from '@/components/ui/button';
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
import { ARCHIVE_TRY_OUT, linesOf, messageOfList } from '@/lib/backups';
import type { Destination, Server } from '@/types/backups';

const sources = { paths: 'Folder dan file', volume: 'Volume Docker' };

interface Props {
    destinations: Destination[];
    servers: Server[];
    onClose: () => void;
}

export function AddFiles({ destinations, servers, onClose }: Props) {
    const { data, setData, transform, errors, processing, post } = useForm({
        compute_node_id: servers.length === 1 ? servers[0].id : null,
        source: 'paths' as keyof typeof sources,
        paths: '',
        leave_out: '',
        volume: '',
        schedule: defaultSchedule(destinations),
    });
    const messages = errors as Partial<Record<string, string>>;

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        transform(({ compute_node_id, source, paths, leave_out, volume, schedule }) => ({
            compute_node_id,
            paths: source === 'paths' ? linesOf(paths) : [],
            leave_out: source === 'paths' ? linesOf(leave_out) : [],
            volume: source === 'volume' ? volume.trim() : null,
            schedule,
        }));
        post('/file-plans', { preserveScroll: true, onSuccess: onClose });
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false} className="sm:max-w-[480px]">
                <DialogHeader>
                    <DialogTitle>Tambah folder atau volume</DialogTitle>
                    <DialogDescription>
                        Disalin langsung dari servernya lewat SSH, satu arsip tiap backup. File program yang sedang
                        berjalan bisa tersalin setengah jadi, jadi database lebih baik di-backup sebagai database.
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex flex-col gap-4">
                    <div className="grid gap-3 sm:grid-cols-2">
                        <FormField id="compute_node_id" label="Server" error={messages.compute_node_id}>
                            <Choice
                                id="compute_node_id"
                                value={String(data.compute_node_id ?? '')}
                                choices={Object.fromEntries(servers.map(({ id, name }) => [String(id), name]))}
                                aria-invalid={Boolean(messages.compute_node_id)}
                                onChange={(id) => setData('compute_node_id', Number(id))}
                            />
                        </FormField>
                        <FormField id="source" label="Yang di-backup">
                            <Choice
                                id="source"
                                value={data.source}
                                choices={sources}
                                onChange={(source) => setData('source', source as keyof typeof sources)}
                            />
                        </FormField>
                    </div>
                    {data.source === 'paths' ? (
                        <>
                            <FormField
                                id="paths"
                                label="Path"
                                hint="Satu per baris, path lengkap seperti /srv/app."
                                error={messageOfList(messages, 'paths', data.paths)}
                            >
                                <Textarea
                                    id="paths"
                                    autoComplete="off"
                                    spellCheck={false}
                                    placeholder="/srv/app"
                                    value={data.paths}
                                    aria-invalid={Boolean(messageOfList(messages, 'paths', data.paths))}
                                    onChange={(event) => setData('paths', event.target.value)}
                                />
                            </FormField>
                            <FormField
                                id="leave_out"
                                label="Kecualikan"
                                hint="Opsional. Satu pola per baris, seperti *.log atau /srv/app/cache."
                                error={messageOfList(messages, 'leave_out', data.leave_out)}
                            >
                                <Textarea
                                    id="leave_out"
                                    autoComplete="off"
                                    spellCheck={false}
                                    value={data.leave_out}
                                    aria-invalid={Boolean(messageOfList(messages, 'leave_out', data.leave_out))}
                                    onChange={(event) => setData('leave_out', event.target.value)}
                                />
                            </FormField>
                        </>
                    ) : (
                        <FormField
                            id="volume"
                            label="Nama volume"
                            hint="Dibaca langsung dari folder Docker, tanpa menjalankan container."
                            error={messages.volume}
                        >
                            <Input
                                id="volume"
                                autoComplete="off"
                                spellCheck={false}
                                placeholder="app_data"
                                value={data.volume}
                                aria-invalid={Boolean(messages.volume)}
                                onChange={(event) => setData('volume', event.target.value)}
                            />
                        </FormField>
                    )}
                    <ScheduleFields
                        schedule={data.schedule}
                        destinations={destinations}
                        tryOut={ARCHIVE_TRY_OUT}
                        errors={Object.fromEntries(
                            Object.entries(messages).map(([field, message]) => [
                                field.replace(/^schedule\./, ''),
                                message,
                            ]),
                        )}
                        onChange={(changes) =>
                            setData((current) => ({ ...current, schedule: { ...current.schedule, ...changes } }))
                        }
                    />
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing}>
                            Mulai backup
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
