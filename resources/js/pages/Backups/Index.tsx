import { Link, usePoll } from '@inertiajs/react';
import { IconDatabaseExport, IconKey, IconPlus } from '@tabler/icons-react';
import { useEffect, useState } from 'react';

import { AddFiles } from '@/components/backups/add-files';
import { AddPlans } from '@/components/backups/add-plans';
import { DestinationForm } from '@/components/backups/destination-form';
import { type Callbacks, DestinationRow } from '@/components/backups/destination-row';
import { KeysDialog, SELF_BACKUP_SECTION } from '@/components/backups/encryption';
import { PlanPanel } from '@/components/backups/plan-panel';
import { PlanRow } from '@/components/backups/plan-row';
import { RcloneMissing } from '@/components/backups/rclone-missing';
import { SelfBackupCard } from '@/components/backups/self-backup';
import { Page, Section, Sections } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import { useConnecting } from '@/hooks/use-connecting';
import { useRole } from '@/hooks/use-role';
import { isBusy, type StorageChoice, storageChoices } from '@/lib/backups';
import { connectLinks } from '@/lib/navigation';
import type {
    Destination,
    Plan,
    RcloneInstallation,
    Removal,
    SelfBackups,
    SelfSchedule,
    Server,
    StorageKeys,
} from '@/types/backups';

interface Props {
    plans: Plan[];
    destinations: Destination[];
    /** The servers that showed another key than when they were first connected. */
    new_host_keys: number[];
    /** The servers that Layer8 reaches over SSH, where everything is backed up from and files are restored to. */
    servers: Server[];
    google_callback: string;
    microsoft_callback: string;
    /** What the rclone that Layer8 runs says that it is, or nothing when there's none. */
    rclone?: string | null;
    /** Only for admins. */
    rclone_installation: RcloneInstallation | null;
    /** Only for admins. */
    self_backup: SelfBackups | null;
    /** What removing each storage does to the backups kept there, by its id. Only for admins. */
    removals: Record<number, Removal> | null;
    /** Only for admins. */
    keys: StorageKeys | null;
}

export default function Index({
    plans,
    destinations,
    new_host_keys,
    servers,
    google_callback,
    microsoft_callback,
    rclone,
    rclone_installation,
    self_backup,
    removals,
    keys,
}: Props) {
    const [openId, setOpenId] = useState<number | null>(null);
    const open = plans.find(({ id }) => id === openId);
    const closePanel = () => setOpenId(null);
    const isRunning = plans.some(isBusy) || self_backup?.is_running;
    const { start, stop } = usePoll(
        3000,
        { only: ['plans', 'destinations', 'new_host_keys', 'self_backup', 'removals', 'keys'] },
        { autoStart: false },
    );

    useEffect(() => {
        if (isRunning) {
            start();
        }

        return stop;
    }, [isRunning]);

    return (
        <Page
            icon={IconDatabaseExport}
            title="Backup"
            panel={open && <PlanPanel plan={open} destinations={destinations} servers={servers} onClose={closePanel} />}
            onClosePanel={closePanel}
        >
            <Sections>
                <Section
                    title="Database dan file"
                    description="Disalin langsung dari servernya ke penyimpanan Anda, sesuai jadwal."
                >
                    <Plans plans={plans} destinations={destinations} servers={servers} onOpen={setOpenId} />
                </Section>
                {self_backup && (
                    <Section
                        id={SELF_BACKUP_SECTION}
                        title="Layer8"
                        description="Database Layer8 sendiri, supaya semuanya bisa dipulihkan kalau servernya hilang."
                    >
                        <SelfBackupCard selfBackup={self_backup} destinations={destinations} />
                    </Section>
                )}
                <Section title="Penyimpanan" description="Tempat menyimpan backup. Bisa lebih dari satu.">
                    {rclone === null && <RcloneMissing installation={rclone_installation} />}
                    <Destinations
                        destinations={destinations}
                        newHostKeys={new_host_keys}
                        plans={plans}
                        callbacks={{ google: google_callback, microsoft: microsoft_callback }}
                        removals={removals}
                        keys={keys}
                        selfPlan={self_backup?.plan ?? null}
                    />
                </Section>
            </Sections>
        </Page>
    );
}

interface PlansProps {
    plans: Plan[];
    destinations: Destination[];
    servers: Server[];
    onOpen: (id: number) => void;
}

function Plans({ plans, destinations, servers, onOpen }: PlansProps) {
    const hasServers = servers.length > 0;
    const [isAdding, setIsAdding] = useConnecting('backup');
    const [isAddingFiles, setIsAddingFiles] = useState(false);
    const canAdd = hasServers && destinations.some(({ checked_at }) => checked_at);
    const { isAdmin, canOpen } = useRole();
    const canConnect = canOpen(connectLinks.server.href);

    return (
        <Card>
            <CardContent className="p-0">
                {plans.length > 0 ? (
                    <ul className="divide-y">
                        {plans.map((plan) => (
                            <PlanRow
                                key={plan.id}
                                plan={plan}
                                destinations={destinations}
                                onOpen={() => onOpen(plan.id)}
                            />
                        ))}
                    </ul>
                ) : (
                    <p className="px-4 py-2.5 text-muted-foreground">
                        {!hasServers && canConnect ? (
                            <>
                                Hubungkan dulu servernya lewat SSH di{' '}
                                <Link href={connectLinks.server.href} className="text-primary hover:underline">
                                    Sinkronisasi
                                </Link>
                                .
                            </>
                        ) : canAdd || !canConnect ? (
                            'Belum ada yang di-backup'
                        ) : (
                            'Tambahkan dulu penyimpanannya di bawah.'
                        )}
                    </p>
                )}
            </CardContent>
            {isAdmin && (
                <CardFooter className="flex-wrap gap-1 px-2 py-1.5">
                    <Button variant="ghost" size="sm" disabled={!canAdd} onClick={() => setIsAdding(true)}>
                        <IconPlus /> Tambah database
                    </Button>
                    <Button variant="ghost" size="sm" disabled={!canAdd} onClick={() => setIsAddingFiles(true)}>
                        <IconPlus /> Tambah folder atau volume
                    </Button>
                </CardFooter>
            )}
            {isAdding && canAdd && <AddPlans destinations={destinations} onClose={() => setIsAdding(false)} />}
            {isAddingFiles && canAdd && (
                <AddFiles destinations={destinations} servers={servers} onClose={() => setIsAddingFiles(false)} />
            )}
        </Card>
    );
}

interface DestinationsProps {
    destinations: Destination[];
    newHostKeys: number[];
    plans: Plan[];
    callbacks: Callbacks;
    removals: Record<number, Removal> | null;
    keys: StorageKeys | null;
    selfPlan: SelfSchedule | null;
}

function Destinations({ destinations, newHostKeys, plans, callbacks, removals, keys, selfPlan }: DestinationsProps) {
    const [isAsked] = useConnecting('storage');
    const [adding, setAdding] = useState<StorageChoice | null>(isAsked ? 'drive' : null);
    const [isShowingRemoved, setIsShowingRemoved] = useState(false);
    const removed = keys?.removed ?? [];
    const { isAdmin } = useRole();

    return (
        <Card>
            {destinations.length > 0 ? (
                <>
                    <CardContent className="p-0">
                        <ul className="divide-y">
                            {destinations.map((destination) => (
                                <DestinationRow
                                    key={destination.id}
                                    destination={destination}
                                    destinations={destinations}
                                    hasNewHostKey={newHostKeys.includes(destination.id)}
                                    plans={plans}
                                    callbacks={callbacks}
                                    keyCount={keys?.counts[destination.id] ?? 0}
                                    removal={removals?.[destination.id] ?? null}
                                    selfPlan={selfPlan}
                                />
                            ))}
                        </ul>
                    </CardContent>
                    {isAdmin && (
                        <CardFooter className="flex-wrap gap-1 px-2 py-1.5">
                            <Button variant="ghost" size="sm" onClick={() => setAdding('drive')}>
                                <IconPlus /> Tambah penyimpanan
                            </Button>
                            {removed.length > 0 && (
                                <RemovedKeys names={removed} onShow={() => setIsShowingRemoved(true)} />
                            )}
                        </CardFooter>
                    )}
                </>
            ) : (
                <>
                    <CardContent className="px-4 py-2.5 text-muted-foreground">Belum ada penyimpanan</CardContent>
                    {isAdmin && (
                        <CardFooter className="flex-wrap justify-center gap-2 py-4">
                            {removed.length > 0 && (
                                <RemovedKeys names={removed} onShow={() => setIsShowingRemoved(true)} />
                            )}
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
                </>
            )}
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
                    destinations={destinations}
                    callbacks={callbacks}
                    onClose={() => setAdding(null)}
                />
            )}
        </Card>
    );
}

/** The keys of storages that were removed stay, for the files that they encrypted there. */
function RemovedKeys({ names, onShow }: { names: string[]; onShow: () => void }) {
    return (
        <Button variant="ghost" size="sm" onClick={onShow}>
            <IconKey /> Kunci {names.join(', ')} (sudah dihapus)
        </Button>
    );
}
