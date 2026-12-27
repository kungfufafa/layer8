import { Link } from '@inertiajs/react';
import { IconCopy, IconDatabase, IconDownload } from '@tabler/icons-react';

import { CopyBlock } from '@/components/copy-block';
import { EncryptionBadge } from '@/components/backups/encryption';
import { SidePanel } from '@/components/side-panel';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { useRole } from '@/hooks/use-role';
import { describeCopy, restoreCommand, sizeOf } from '@/lib/backups';
import { formatDateTime, formatSize } from '@/lib/inventory';
import { hrefOf } from '@/lib/navigation';
import type { Backup, Destination, Plan } from '@/types/backups';

function describeTest({ is_testing, tested_at, test_failure }: Backup) {
    if (is_testing) {
        return 'Sedang dicoba dipulihkan...';
    }

    if (test_failure) {
        return `Gagal dipulihkan: ${test_failure}`;
    }

    return tested_at && `Berhasil dipulihkan saat dicoba ${formatDateTime(tested_at)}`;
}

function Files({ backup, destinations }: { backup: Backup; destinations: Destination[] }) {
    const { id, files, failure, started_at, status, test_failure, encryption_key_id, copy } = backup;
    const test = describeTest(backup);
    const hasCopy = copy?.status === 'succeeded';
    const { isAdmin } = useRole();

    return (
        <li className="flex flex-col gap-1.5 py-3">
            <div className="flex items-center gap-2">
                <p className="font-medium">{formatDateTime(started_at)}</p>
                {files.length > 0 && <span className="text-xs text-muted-foreground">{sizeOf(backup)}</span>}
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
                {files.map(({ database, path, size }, index) => (
                    <li key={path} className="flex h-8 items-center gap-2">
                        <span className="min-w-0 truncate">{database}</span>
                        <span className="text-xs text-muted-foreground">{formatSize(size)}</span>
                        {isAdmin && (
                            <Button
                                variant="ghost"
                                size="icon-sm"
                                className="ml-auto"
                                aria-label={`Unduh ${database}`}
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
                                aria-label={`Unduh ${database} dari salinan kedua`}
                                title="Unduh dari salinan kedua"
                                render={<a href={`/backups/${id}/files/${index}?side=copy`} download />}
                                nativeButton={false}
                            >
                                <IconCopy />
                            </Button>
                        )}
                    </li>
                ))}
            </ul>
        </li>
    );
}

/** What a plan has backed up so far, and how to get it back. */
interface PanelProps {
    plan: Plan;
    destinations: Destination[];
    onClose: () => void;
}

export function PlanPanel({ plan, destinations, onClose }: PanelProps) {
    const example = plan.backups.flatMap(({ files }) => files)[0];

    return (
        <SidePanel
            label={`Backup ${plan.name}`}
            onClose={onClose}
            header={
                <>
                    <IconDatabase className="size-4 text-foreground-secondary" />
                    <Link href={hrefOf(plan.store)} className="truncate font-medium hover:underline">
                        {plan.name}
                    </Link>
                </>
            }
        >
            <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-3 py-1">
                <ul className="divide-y">
                    {plan.backups.map((backup) => (
                        <Files key={backup.id} backup={backup} destinations={destinations} />
                    ))}
                </ul>
                {example && (
                    <section className="flex flex-col gap-1.5 pb-3">
                        <h3 className="font-medium">Memulihkan</h3>
                        <p className="text-xs text-muted-foreground">
                            Unduh filenya, buat database kosong, lalu jalankan ini di tempat databasenya. Bisa juga
                            tanpa Layer8. Unduhan dari Layer8 sudah didekripsi.
                        </p>
                        <CopyBlock
                            label="Perintah untuk memulihkan"
                            text={restoreCommand(plan, example.path.split('/').at(-1) ?? '')}
                        />
                    </section>
                )}
            </div>
        </SidePanel>
    );
}
