import { Link, usePoll } from '@inertiajs/react';
import { IconDatabaseExport, IconPlus } from '@tabler/icons-react';
import { useEffect, useState } from 'react';

import { AddPlans } from '@/components/backups/add-plans';
import { DestinationForm } from '@/components/backups/destination-form';
import { type Callbacks, DestinationRow } from '@/components/backups/destination-row';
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
import type { Destination, Plan, RcloneInstallation, SelfBackups } from '@/types/backups';

interface Props {
    plans: Plan[];
    destinations: Destination[];
    /** The servers that showed another key than when they were first connected. */
    new_host_keys: number[];
    has_servers: boolean;
    google_callback: string;
    microsoft_callback: string;
    /** What the rclone that Layer8 runs says that it is, or nothing when there's none. */
    rclone?: string | null;
    /** Only for admins. */
    rclone_installation: RcloneInstallation | null;
    /** Only for admins. */
    self_backup: SelfBackups | null;
}

export default function Index({
    plans,
    destinations,
    new_host_keys,
    has_servers,
    google_callback,
    microsoft_callback,
    rclone,
    rclone_installation,
    self_backup,
}: Props) {
    const [openId, setOpenId] = useState<number | null>(null);
    const open = plans.find(({ id }) => id === openId);
    const closePanel = () => setOpenId(null);
    const isRunning = plans.some(isBusy) || self_backup?.is_running;
    const { start, stop } = usePoll(
        3000,
        { only: ['plans', 'destinations', 'new_host_keys', 'self_backup'] },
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
            panel={open && <PlanPanel plan={open} destinations={destinations} onClose={closePanel} />}
            onClosePanel={closePanel}
        >
            <Sections>
                <Section
                    title="Database"
                    description="Disalin langsung dari servernya ke penyimpanan Anda, sesuai jadwal."
                >
                    <Plans plans={plans} destinations={destinations} hasServers={has_servers} onOpen={setOpenId} />
                </Section>
                {self_backup && (
                    <Section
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
                    />
                </Section>
            </Sections>
        </Page>
    );
}

interface PlansProps {
    plans: Plan[];
    destinations: Destination[];
    hasServers: boolean;
    onOpen: (id: number) => void;
}

function Plans({ plans, destinations, hasServers, onOpen }: PlansProps) {
    const [isAdding, setIsAdding] = useConnecting('backup');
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
                            'Belum ada database yang di-backup'
                        ) : (
                            'Tambahkan dulu penyimpanannya di bawah.'
                        )}
                    </p>
                )}
            </CardContent>
            {isAdmin && (
                <CardFooter className="px-2 py-1.5">
                    <Button variant="ghost" size="sm" disabled={!canAdd} onClick={() => setIsAdding(true)}>
                        <IconPlus /> Tambah database
                    </Button>
                </CardFooter>
            )}
            {isAdding && canAdd && <AddPlans destinations={destinations} onClose={() => setIsAdding(false)} />}
        </Card>
    );
}

interface DestinationsProps {
    destinations: Destination[];
    newHostKeys: number[];
    plans: Plan[];
    callbacks: Callbacks;
}

function Destinations({ destinations, newHostKeys, plans, callbacks }: DestinationsProps) {
    const [isAsked] = useConnecting('storage');
    const [adding, setAdding] = useState<StorageChoice | null>(isAsked ? 'drive' : null);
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
                                />
                            ))}
                        </ul>
                    </CardContent>
                    {isAdmin && (
                        <CardFooter className="px-2 py-1.5">
                            <Button variant="ghost" size="sm" onClick={() => setAdding('drive')}>
                                <IconPlus /> Tambah penyimpanan
                            </Button>
                        </CardFooter>
                    )}
                </>
            ) : (
                <>
                    <CardContent className="px-4 py-2.5 text-muted-foreground">Belum ada penyimpanan</CardContent>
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
                </>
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
