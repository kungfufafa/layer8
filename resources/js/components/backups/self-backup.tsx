import { router, useForm } from '@inertiajs/react';
import { IconClock, IconDatabase, IconDotsVertical, IconKey, IconPlayerPlay, IconTrash } from '@tabler/icons-react';
import { type SubmitEvent, useState } from 'react';

import { EncryptionBadge } from '@/components/backups/encryption';
import { defaultSchedule, ScheduleFields } from '@/components/backups/schedule-fields';
import { StorageLinks } from '@/components/backups/storage-links';
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { describeCopy, describeSchedule, encryptionOf, planStatuses, selfStatusOf } from '@/lib/backups';
import { formatDateTime, formatSize } from '@/lib/inventory';
import { formatDuration } from '@/lib/monitors';
import type { Destination, SelfBackup, SelfBackups, SelfSchedule } from '@/types/backups';

const RECOVERY_GUIDE = 'https://github.com/kungfufafa/layer8/blob/main/docs/pemulihan.md';

interface Props {
    selfBackup: SelfBackups;
    destinations: Destination[];
}

/** Layer8's own database, with every login that it keeps, backed up to one of the storages. */
export function SelfBackupCard({ selfBackup, destinations }: Props) {
    const [action, setAction] = useState<'edit' | 'remove' | null>(null);
    const { plan, backups, is_running, key_fingerprint } = selfBackup;
    const [latest] = backups;
    const lastSucceeded = backups.find(({ status }) => status === 'succeeded');
    const destination = destinations.find(({ id }) => id === plan?.backup_destination_id);
    const second = destinations.find(({ id }) => id === plan?.copy_destination_id);
    const { label, color } = planStatuses[selfStatusOf(selfBackup)];
    const close = () => setAction(null);

    return (
        <Card>
            <CardContent className="p-0">
                <div className="flex flex-wrap items-center gap-x-3 gap-y-2 py-2.5 pr-2 pl-3">
                    <IconDatabase className="size-5 shrink-0 text-foreground-secondary" />
                    <div className="min-w-0 flex-1 basis-48">
                        <p className="font-medium">Database Layer8</p>
                        {latest?.failure && (
                            <p className="text-xs whitespace-pre-line wrap-anywhere text-destructive">
                                {latest.failure}
                            </p>
                        )}
                        <p className="text-xs text-muted-foreground">
                            {plan ? (
                                <>
                                    {`${describeSchedule(plan)}${zoneOf(plan)} ke `}
                                    <StorageLinks
                                        storages={[destination, second].filter((storage) => storage !== undefined)}
                                    />
                                    {[
                                        encryptionOf(plan, destinations),
                                        lastSucceeded &&
                                            `terakhir berhasil ${formatDateTime(lastSucceeded.started_at)}`,
                                    ]
                                        .filter(Boolean)
                                        .map((part) => ` · ${part}`)}
                                </>
                            ) : (
                                'Belum di-backup terjadwal'
                            )}
                        </p>
                    </div>
                    <div className="ml-auto flex items-center gap-3">
                        <Badge variant={color}>{label}</Badge>
                        {plan ? (
                            <DropdownMenu>
                                <DropdownMenuTrigger
                                    render={<Button variant="ghost" size="icon-sm" aria-label="Atur backup Layer8" />}
                                >
                                    <IconDotsVertical />
                                </DropdownMenuTrigger>
                                <DropdownMenuContent align="end" className="w-auto">
                                    <DropdownMenuItem
                                        disabled={is_running}
                                        onClick={() =>
                                            router.post(
                                                '/self-backups',
                                                {},
                                                { preserveScroll: true, only: ['self_backup'] },
                                            )
                                        }
                                    >
                                        <IconPlayerPlay /> Backup sekarang
                                    </DropdownMenuItem>
                                    <DropdownMenuItem onClick={() => setAction('edit')}>
                                        <IconClock /> Ubah jadwal
                                    </DropdownMenuItem>
                                    <DropdownMenuItem variant="destructive" onClick={() => setAction('remove')}>
                                        <IconTrash /> Berhenti backup
                                    </DropdownMenuItem>
                                </DropdownMenuContent>
                            </DropdownMenu>
                        ) : (
                            <Button
                                variant="outline"
                                size="sm"
                                disabled={!destinations.some(({ checked_at }) => checked_at)}
                                onClick={() => setAction('edit')}
                            >
                                <IconClock /> Atur jadwal
                            </Button>
                        )}
                    </div>
                </div>
                {backups.length > 0 && (
                    <ul aria-label="Riwayat backup Layer8" className="divide-y border-t">
                        {backups.map((backup) => (
                            <Run
                                key={backup.id}
                                backup={backup}
                                isRunning={is_running && backup === latest}
                                currentKey={key_fingerprint}
                                destinations={destinations}
                            />
                        ))}
                    </ul>
                )}
            </CardContent>
            <CardFooter className="flex-col items-start gap-1 border-t px-4 py-3 text-xs text-muted-foreground">
                <p className="flex items-center gap-1.5 font-medium text-foreground">
                    <IconKey className="size-4" /> APP_KEY tidak ikut di-backup
                </p>
                <p>
                    Token, kunci SSH, dan pengaturan penyimpanan di dalam backup hanya terbuka dengan APP_KEY yang
                    dipakai saat backup dibuat. Simpan APP_KEY di password manager, di luar server ini. Sidik jari
                    APP_KEY sekarang <span className="font-mono text-foreground">{key_fingerprint}</span>, sama dengan
                    yang tertulis di nama file backup-nya.{' '}
                    <a href={RECOVERY_GUIDE} target="_blank" rel="noreferrer" className="text-primary hover:underline">
                        Cara memulihkan
                    </a>
                </p>
            </CardFooter>
            {action === 'edit' && <SelfPlanForm plan={plan} destinations={destinations} onClose={close} />}
            {action === 'remove' && (
                <AlertDialog open onOpenChange={(isOpen) => !isOpen && close()}>
                    <AlertDialogContent>
                        <AlertDialogHeader>
                            <AlertDialogTitle>Berhenti mem-backup Layer8?</AlertDialogTitle>
                            <AlertDialogDescription>
                                File yang sudah tersimpan di {destination?.name} tidak dihapus, dan riwayatnya tetap ada
                                di sini.
                            </AlertDialogDescription>
                        </AlertDialogHeader>
                        <AlertDialogFooter>
                            <AlertDialogCancel>Batal</AlertDialogCancel>
                            <AlertDialogAction
                                variant="destructive"
                                onClick={() =>
                                    router.delete('/self-backup-plan', { preserveScroll: true, onSuccess: close })
                                }
                            >
                                Berhenti
                            </AlertDialogAction>
                        </AlertDialogFooter>
                    </AlertDialogContent>
                </AlertDialog>
            )}
        </Card>
    );
}

interface RunProps {
    backup: SelfBackup;
    destinations: Destination[];
    /** False for one that ran longer than it may, which has failed although nothing recorded that yet. */
    isRunning: boolean;
    currentKey: string;
}

function Run({ backup, isRunning, currentKey, destinations }: RunProps) {
    const { status, size, failure, is_inherited, started_at, finished_at, key_fingerprint, encryption_key_id, copy } =
        backup;

    return (
        <li className="flex flex-col gap-0.5 px-3 py-2 text-xs">
            <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
                <span className="font-medium">{formatDateTime(started_at)}</span>
                {size !== null && <span className="text-muted-foreground">{formatSize(size)}</span>}
                {finished_at && (
                    <span className="text-muted-foreground">
                        {formatDuration(Date.parse(finished_at) - Date.parse(started_at))}
                    </span>
                )}
                <span className="font-mono text-muted-foreground">APP_KEY {key_fingerprint}</span>
                <span className="ml-auto flex gap-1.5">
                    {status === 'succeeded' && <EncryptionBadge keyId={encryption_key_id} />}
                    {is_inherited && (
                        <Badge title="Dibuat sebelum database ini dipulihkan. File-nya tidak dihapus otomatis.">
                            Sebelum pemulihan
                        </Badge>
                    )}
                    {key_fingerprint !== currentKey && <Badge variant="orange">APP_KEY lama</Badge>}
                    {isRunning && <Badge variant="sky">Sedang berjalan</Badge>}
                    {(status === 'failed' || (status === 'running' && !isRunning)) && (
                        <Badge variant="red">Gagal</Badge>
                    )}
                </span>
            </div>
            {failure && <p className="whitespace-pre-line wrap-anywhere text-destructive">{failure}</p>}
            {copy && (
                <p
                    className={
                        copy.status === 'failed' || copy.failure
                            ? 'whitespace-pre-line wrap-anywhere text-destructive'
                            : 'text-muted-foreground'
                    }
                >
                    {describeCopy(copy, destinations)}
                </p>
            )}
        </li>
    );
}

interface SelfPlanFormProps {
    plan: SelfSchedule | null;
    destinations: Destination[];
    onClose: () => void;
}

function SelfPlanForm({ plan, destinations, onClose }: SelfPlanFormProps) {
    const { backup_destination_id, copy_destination_id, frequency, hour, timezone, keep_days } =
        plan ?? defaultSchedule(destinations);
    const { data, setData, errors, processing, put } = useForm<SelfSchedule>({
        backup_destination_id,
        copy_destination_id,
        frequency,
        hour,
        timezone,
        keep_days,
    });

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        put('/self-backup-plan', { preserveScroll: true, onSuccess: onClose });
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false}>
                <DialogHeader>
                    <DialogTitle>{plan ? 'Ubah jadwal backup Layer8' : 'Backup Layer8 terjadwal'}</DialogTitle>
                    <DialogDescription>
                        Seluruh database Layer8 disalin ke penyimpanan ini, tanpa APP_KEY. Simpan APP_KEY sendiri,
                        karena tanpa kunci itu token dan kunci di dalam backup tidak bisa dibuka.
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex flex-col gap-4">
                    <ScheduleFields
                        schedule={data}
                        destinations={destinations}
                        errors={errors}
                        onChange={(changes) => setData((current) => ({ ...current, ...changes }))}
                    />
                    {data.frequency !== 'hourly' && (
                        <p className="-mt-2 text-xs text-muted-foreground">
                            Jamnya menurut zona waktu {data.timezone}
                            {plan ? ', seperti saat jadwal ini dibuat.' : ', sama dengan browser ini.'}
                        </p>
                    )}
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing}>
                            Simpan
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}

/** The time zone of the hour, which hourly backups don't have. */
function zoneOf({ frequency, timezone }: SelfSchedule) {
    return frequency === 'hourly' ? '' : ` (${timezone})`;
}
