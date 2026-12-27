import { IconCloud, IconPlus } from '@tabler/icons-react';
import { useState } from 'react';

import { Page, Sections } from '@/components/page';
import { DestinationForm } from '@/components/storages/destination-form';
import { RcloneMissing } from '@/components/storages/rclone-missing';
import { StorageCard } from '@/components/storages/storage-card';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import { useConnecting } from '@/hooks/use-connecting';
import { useRole } from '@/hooks/use-role';
import { type StorageChoice, storageChoices } from '@/lib/backups';
import type { RcloneInstallation } from '@/types/backups';
import type { Storage } from '@/types/storages';

interface Props {
    storages: Storage[];
    /** The servers that showed another key than when they were first connected. */
    new_host_keys: number[];
    /** What each storage keeps backups of, by its id. Only for admins. */
    used_by: Record<number, string[]> | null;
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
    google_callback,
    microsoft_callback,
    rclone,
    rclone_installation,
}: Props) {
    const [isAsked] = useConnecting('storage');
    const { isAdmin } = useRole();
    const [adding, setAdding] = useState<StorageChoice | null>(isAsked && isAdmin ? 'drive' : null);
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
                                callbacks={callbacks}
                            />
                        ))}
                    </div>
                ) : (
                    <Card>
                        <CardContent className="px-4 py-2.5 text-muted-foreground">
                            {isAdmin ? 'Belum ada penyimpanan' : 'Belum ada penyimpanan yang dibagikan ke Anda'}
                        </CardContent>
                        {isAdmin && (
                            <CardFooter className="flex-wrap justify-center gap-2 py-4">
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
            {adding && (
                <DestinationForm
                    initialChoice={adding}
                    destinations={storages}
                    callbacks={callbacks}
                    onClose={() => setAdding(null)}
                />
            )}
        </Page>
    );
}
