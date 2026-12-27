import { Link } from '@inertiajs/react';
import { IconCopy, IconDownload, IconFolderOpen } from '@tabler/icons-react';
import { useState } from 'react';

import { CopyBlock } from '@/components/copy-block';
import { EncryptionBadge } from '@/components/backups/encryption';
import { RestoreFiles } from '@/components/backups/restore-files';
import { SidePanel } from '@/components/side-panel';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { useRole } from '@/hooks/use-role';
import {
    describeCopy,
    describeRestore,
    describeSource,
    restoreCommand,
    sizeOf,
    sourceIcons,
    triedAs,
} from '@/lib/backups';
import { formatDateTime, formatSize } from '@/lib/inventory';
import { formatDuration } from '@/lib/monitors';
import { hrefOf } from '@/lib/navigation';
import type { Backup, BackupFile, Destination, Plan, Server, Source } from '@/types/backups';

function describeTest({ is_testing, tested_at, test_failure }: Backup, source: Source) {
    if (is_testing) {
        return `Sedang dicoba ${triedAs(source)}...`;
    }

    if (test_failure) {
        return `Gagal ${triedAs(source)}: ${test_failure}`;
    }

    return tested_at && `Berhasil ${triedAs(source)} saat dicoba ${formatDateTime(tested_at)}`;
}

/** What a person knows a file of a backup by. */
const nameOf = (file: BackupFile) => ('database' in file ? file.database : `Arsip, ${file.entries} entri`);

interface FilesProps {
    backup: Backup;
    source: Source;
    destinations: Destination[];
    onRestore: () => void;
}

function Files({ backup, source, destinations, onRestore }: FilesProps) {
    const { id, files, failure, started_at, finished_at, status, test_failure, encryption_key_id, copy, restores } =
        backup;
    const test = describeTest(backup, source);
    const hasCopy = copy?.status === 'succeeded';
    const { isAdmin } = useRole();

    return (
        <li className="flex flex-col gap-1.5 py-3">
            <div className="flex items-center gap-2">
                <p className="font-medium">{formatDateTime(started_at)}</p>
                {files.length > 0 && <span className="text-xs text-muted-foreground">{sizeOf(backup)}</span>}
                {finished_at && (
                    <span className="text-xs text-muted-foreground">
                        {formatDuration(Date.parse(finished_at) - Date.parse(started_at))}
                    </span>
                )}
                <span className="ml-auto flex gap-1.5">
                    {status === 'succeeded' && <EncryptionBadge keyId={encryption_key_id} />}
                    {status === 'running' && <Badge variant="sky">Sedang berjalan</Badge>}
                    {status === 'failed' && <Badge variant="red">Gagal</Badge>}
                </span>
            </div>
            {failure && <p className="text-xs whitespace-pre-line wrap-anywhere text-destructive">{failure}</p>}
            {copy && (
                <p
                    className={
                        copy.status === 'failed' || copy.failure
                            ? 'text-xs whitespace-pre-line wrap-anywhere text-destructive'
                            : 'text-xs text-muted-foreground'
                    }
                >
                    {describeCopy(copy, destinations)}
                </p>
            )}
            {test && (
                <p
                    className={
                        test_failure ? 'text-xs wrap-anywhere text-destructive' : 'text-xs text-muted-foreground'
                    }
                >
                    {test}
                </p>
            )}
            <ul>
                {files.map((file, index) => (
                    <li key={file.path} className="flex h-8 items-center gap-2">
                        <span className="min-w-0 truncate">{nameOf(file)}</span>
                        <span className="text-xs text-muted-foreground">{formatSize(file.size)}</span>
                        {isAdmin && (
                            <Button
                                variant="ghost"
                                size="icon-sm"
                                className="ml-auto"
                                aria-label={`Unduh ${nameOf(file)}`}
                                render={<a href={`/backups/${id}/files/${index}`} download />}
                                nativeButton={false}
                            >
                                <IconDownload />
                            </Button>
                        )}
                        {isAdmin && hasCopy && (
                            <Button
                                variant="ghost"
                                size="icon-sm"
                                aria-label={`Unduh ${nameOf(file)} dari salinan kedua`}
                                title="Unduh dari salinan kedua"
                                render={<a href={`/backups/${id}/files/${index}?side=copy`} download />}
                                nativeButton={false}
                            >
                                <IconCopy />
                            </Button>
                        )}
                        {isAdmin && 'entries' in file && status === 'succeeded' && (
                            <Button
                                variant="ghost"
                                size="icon-sm"
                                aria-label="Pulihkan ke folder baru"
                                title="Pulihkan ke folder baru"
                                onClick={onRestore}
                            >
                                <IconFolderOpen />
                            </Button>
                        )}
                    </li>
                ))}
            </ul>
            {files.map(
                (file) =>
                    'remark' in file &&
                    file.remark && (
                        <p key={file.path} className="text-xs wrap-anywhere text-muted-foreground">
                            {file.remark}
                        </p>
                    ),
            )}
            {restores.map((restore) => (
                <p
                    key={restore.id}
                    className={
                        restore.status === 'failed'
                            ? 'text-xs wrap-anywhere text-destructive'
                            : 'text-xs wrap-anywhere text-muted-foreground'
                    }
                >
                    {describeRestore(restore, source)}
                </p>
            ))}
        </li>
    );
}

/** What a plan has backed up so far, and how to get it back. */
interface PanelProps {
    plan: Plan;
    destinations: Destination[];
    servers: Server[];
    onClose: () => void;
}

export function PlanPanel({ plan, destinations, servers, onClose }: PanelProps) {
    const [restoring, setRestoring] = useState<Backup | null>(null);
    const example = plan.backups.flatMap(({ files }) => files)[0];
    const Icon = sourceIcons[plan.source.kind];
    const source = describeSource(plan.source);

    return (
        <SidePanel
            label={`Backup ${plan.name}`}
            onClose={onClose}
            header={
                <>
                    <Icon className="size-4 text-foreground-secondary" />
                    <Link href={hrefOf(plan.store)} className="truncate font-medium hover:underline">
                        {plan.name}
                    </Link>
                </>
            }
        >
            <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-3 py-1">
                {source && <p className="pt-2 text-xs wrap-anywhere text-muted-foreground">{source}</p>}
                <ul className="divide-y">
                    {plan.backups.map((backup) => (
                        <Files
                            key={backup.id}
                            backup={backup}
                            source={plan.source}
                            destinations={destinations}
                            onRestore={() => setRestoring(backup)}
                        />
                    ))}
                </ul>
                {example && (
                    <section className="flex flex-col gap-1.5 pb-3">
                        <h3 className="font-medium">Memulihkan</h3>
                        <p className="text-xs text-muted-foreground">
                            {plan.source.kind === 'database'
                                ? 'Unduh filenya, buat database kosong, lalu jalankan ini di tempat databasenya.'
                                : 'Unduh arsipnya, lalu buka di folder baru dengan ini.'}{' '}
                            Bisa juga tanpa Layer8. Unduhan dari Layer8 sudah didekripsi.
                        </p>
                        <CopyBlock
                            label="Perintah untuk memulihkan"
                            text={restoreCommand(plan, example.path.split('/').at(-1) ?? '')}
                        />
                    </section>
                )}
            </div>
            {restoring && (
                <RestoreFiles
                    plan={plan}
                    backup={restoring}
                    destinations={destinations}
                    servers={servers}
                    onClose={() => setRestoring(null)}
                />
            )}
        </SidePanel>
    );
}
