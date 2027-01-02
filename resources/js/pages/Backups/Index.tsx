import { Link, router, usePage, usePoll } from '@inertiajs/react';
import { IconCloud, IconDatabaseExport, IconPlus } from '@tabler/icons-react';
import { useEffect, useState } from 'react';

import { AddFiles } from '@/components/backups/add-files';
import { AddPlans } from '@/components/backups/add-plans';
import { SELF_BACKUP_SECTION } from '@/components/backups/encryption';
import { PlanPanel } from '@/components/backups/plan-panel';
import { PlanRow } from '@/components/backups/plan-row';
import { SelfBackupCard } from '@/components/backups/self-backup';
import { Page, Section, Sections } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import { useConnecting } from '@/hooks/use-connecting';
import { useRole } from '@/hooks/use-role';
import { isBusy } from '@/lib/backups';
import { connectLinks, queryOf } from '@/lib/navigation';
import type { Destination, Plan, SelfBackups, Server, StorageKeys } from '@/types/backups';

interface Props {
    plans: Plan[];
    destinations: Destination[];
    /** The servers that Layer8 reaches over SSH, where everything is backed up from and files are restored to. */
    servers: Server[];
    /** Only for admins. */
    self_backup: SelfBackups | null;
    /** Which key opens each backup, for admins. */
    keys: StorageKeys | null;
}

export default function Index({ plans, destinations, servers, self_backup }: Props) {
    const [openId, setOpenId] = useState<number | null>(null);
    const open = plans.find(({ id }) => id === openId);
    const closePanel = () => setOpenId(null);
    const isRunning = plans.some(isBusy) || self_backup?.is_running;
    const { start, stop } = usePoll(
        3000,
        { only: ['plans', 'destinations', 'self_backup', 'keys'] },
        { autoStart: false },
    );
    const { url } = usePage();

    // Storages were added here before they had a page of their own, and older links still lead here...
    useEffect(() => {
        if (queryOf(url).get('connect') === 'storage') {
            router.visit(connectLinks.storage.href, { replace: true });
        }
    }, []);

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
            actions={
                <Button variant="outline" size="sm" nativeButton={false} render={<Link href="/backup-destinations" />}>
                    <IconCloud /> <span className="max-md:sr-only">Penyimpanan</span>
                </Button>
            }
            panel={open && <PlanPanel plan={open} destinations={destinations} servers={servers} onClose={closePanel} />}
            onClosePanel={closePanel}
        >
            <Sections>
                <Section
                    title="Database dan file"
                    description="Disalin langsung dari servernya ke penyimpanan Anda, sesuai jadwal. Enkripsi dan kuncinya diatur di halaman tiap penyimpanan."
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
    const [isAdding, setIsAdding, finish] = useConnecting('backup');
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
                            <>
                                Tambahkan dulu penyimpanannya di{' '}
                                <Link href={connectLinks.storage.href} className="text-primary hover:underline">
                                    Penyimpanan
                                </Link>
                                .
                            </>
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
            {isAdding && canAdd && (
                <AddPlans destinations={destinations} onClose={() => setIsAdding(false)} onSaved={finish} />
            )}
            {isAddingFiles && canAdd && (
                <AddFiles destinations={destinations} servers={servers} onClose={() => setIsAddingFiles(false)} />
            )}
        </Card>
    );
}
