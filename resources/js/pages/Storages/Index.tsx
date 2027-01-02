import { IconCloud, IconKey, IconPlus } from '@tabler/icons-react';
import { useState } from 'react';

import { KeysDialog } from '@/components/backups/encryption';
import { Page, Sections } from '@/components/page';
import { DestinationForm } from '@/components/storages/destination-form';
import { RcloneMissing } from '@/components/storages/rclone-missing';
import { StorageCard } from '@/components/storages/storage-card';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import { useConnecting } from '@/hooks/use-connecting';
import { useRole } from '@/hooks/use-role';
import { type StorageChoice, storageChoices } from '@/lib/backups';
import type { RcloneInstallation, Removal, StorageKeys } from '@/types/backups';
import type { Storage } from '@/types/storages';

interface Props {
    storages: Storage[];
    /** The servers that showed another key than when they were first connected. */
    new_host_keys: number[];
    /** What each storage keeps backups or second copies of, by its id. Only for admins. */
    used_by: Record<number, string[]> | null;
    /** What removing each storage does to the backups kept there, by its id. Only for admins. */
    removals: Record<number, Removal> | null;
    /** Only for admins. */
    keys: StorageKeys | null;
    /** Whether Layer8 backs up its own database, where the encryption keys are. */
    has_self_backup: boolean;
    google_callback: string;
    microsoft_callback: string;
    /** What the rclone that Layer8 runs says that it is, or nothing when there's none. */
    rclone?: string | null;
    /** Only for admins. */
    rclone_installation: RcloneInstallation | null;
}

export default function Index({
    storages,
    new_host_keys,
    used_by,
    removals,
    keys,
    has_self_backup,
    google_callback,
    microsoft_callback,
    rclone,
    rclone_installation,
}: Props) {
    const [isAsked, , finish] = useConnecting('storage');
    const { isAdmin } = useRole();
    const [adding, setAdding] = useState<StorageChoice | null>(isAsked && isAdmin ? 'drive' : null);
    const [isShowingRemoved, setIsShowingRemoved] = useState(false);
    const removed = keys?.removed ?? [];
    const removedKeys = removed.length > 0 && (
        <Button variant="ghost" size="sm" onClick={() => setIsShowingRemoved(true)}>
            <IconKey /> Kunci {removed.join(', ')} (sudah dihapus)
        </Button>
    );
    const callbacks = { google: google_callback, microsoft: microsoft_callback };

    return (
        <Page
            icon={IconCloud}
            title="Penyimpanan"
            actions={
                isAdmin &&
                storages.length > 0 && (
                    <Button variant="outline" size="sm" onClick={() => setAdding('drive')}>
                        <IconPlus /> <span className="max-md:sr-only">Tambah penyimpanan</span>
                    </Button>
                )
            }
        >
            <Sections isWide>
                <p className="text-muted-foreground">
                    Backup dan file tim di cloud masing-masing. Filenya tetap di sana, Layer8 hanya membukanya.
                </p>
                {rclone === null && <RcloneMissing installation={rclone_installation} />}
                {storages.length > 0 ? (
                    <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
                        {storages.map((storage) => (
                            <StorageCard
                                key={storage.id}
                                storage={storage}
                                storages={storages}
                                hasNewHostKey={new_host_keys.includes(storage.id)}
                                usedBy={used_by?.[storage.id] ?? []}
                                keyCount={keys?.counts[storage.id] ?? 0}
                                removal={removals?.[storage.id] ?? null}
                                hasSelfBackup={has_self_backup}
                                callbacks={callbacks}
                            />
                        ))}
                        {removedKeys && <div className="sm:col-span-2 xl:col-span-3">{removedKeys}</div>}
                    </div>
                ) : (
                    <Card>
                        <CardContent className="px-4 py-2.5 text-muted-foreground">
                            {isAdmin ? 'Belum ada penyimpanan' : 'Belum ada penyimpanan yang dibagikan ke Anda'}
                        </CardContent>
                        {isAdmin && (
                            <CardFooter className="flex-wrap justify-center gap-2 py-4">
                                {removedKeys}
                                {Object.entries(storageChoices).map(([choice, { label, icon: Icon }]) => (
                                    <Button
                                        key={choice}
                                        variant="outline"
                                        onClick={() => setAdding(choice as StorageChoice)}
                                    >
                                        <Icon /> {label}
                                    </Button>
                                ))}
                            </CardFooter>
                        )}
                    </Card>
                )}
            </Sections>
            {isShowingRemoved && (
                <KeysDialog
                    title="Kunci enkripsi penyimpanan yang sudah dihapus"
                    url="/removed-storage-keys"
                    onClose={() => setIsShowingRemoved(false)}
                />
            )}
            {adding && (
                <DestinationForm
                    initialChoice={adding}
                    destinations={storages}
                    callbacks={callbacks}
                    onClose={() => setAdding(null)}
                    onSaved={() => {
                        setAdding(null);
                        finish();
                    }}
                />
            )}
        </Page>
    );
}
