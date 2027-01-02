import { usePoll } from '@inertiajs/react';
import { IconHome } from '@tabler/icons-react';
import { useEffect, useMemo, useRef } from 'react';

import { AddMenu } from '@/components/home/add-menu';
import { Attention } from '@/components/home/attention';
import { ClientMap } from '@/components/home/client-map';
import { Endings } from '@/components/home/endings';
import { FirstSteps } from '@/components/home/first-steps';
import { Glances, type Monitored, type Sync } from '@/components/home/glances';
import { Headline } from '@/components/home/headline';
import { OpenWindows } from '@/components/home/open-windows';
import { Recorded } from '@/components/home/recorded';
import { isSetUp, type Setup, SetupSteps } from '@/components/home/setup-steps';
import { Interruptions } from '@/components/interruptions';
import { Empty, Page, Section, Sections } from '@/components/page';
import { Card, CardContent } from '@/components/ui/card';
import { hasRecords, useDirectory } from '@/hooks/use-directory';
import { useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { useSetupHidden } from '@/hooks/use-setup-hidden';
import { keyOf } from '@/lib/inventory';
import { type Ending, isUrgent } from '@/lib/overview';
import type { Interruption } from '@/types/interruptions';
import type { AdminProblem, EntityKey, Problem } from '@/types/inventory';
import type { MaintenanceWindow } from '@/types/maintenance';

interface Props {
    problems: Problem[];
    /** Apart from the inventory, so in no scope. Empty for anyone but admins. */
    admin_problems: AdminProblem[];
    interruptions: Interruption[];
    monitors: Monitored[];
    /** The databases with a backup schedule. */
    backed_up: EntityKey[];
    /** What runs out within a year or already did, with the first one to end at the top. */
    renewals: Ending[];
    sync: Sync;
    setup: Setup;
    open_windows: MaintenanceWindow[];
}

export default function Home({ problems, admin_problems, renewals, setup, open_windows, ...glances }: Props) {
    const { listings } = useDirectory();
    const { scope, includes } = useScope();
    const isHidden = useSetupHidden();
    const { canEdit, isAdmin } = useRole();
    const scroller = useRef<HTMLDivElement>(null);
    const hasInventory = hasRecords(listings);
    const hasData = hasInventory || setup.account || setup.server;
    const hasStarted = hasData && setup.telegram;
    const showsSetup = isAdmin && !scope && !(isHidden && hasInventory) && !(hasStarted && isSetUp(setup));
    const hasOverview = hasInventory || admin_problems.length > 0;
    const scopeKey = scope ? keyOf(scope) : null;

    const inScope = useMemo(() => problems.filter(({ entity }) => includes(entity)), [problems, includes]);
    const urgent = useMemo(() => inScope.filter(isUrgent), [inScope]);
    const everyUrgent = useMemo(() => problems.filter(isUrgent), [problems]);
    const endings = useMemo(
        () => renewals.filter(({ id }) => includes({ entity_type: 'subscription', id })),
        [renewals, includes],
    );
    const apart = scope ? [] : admin_problems;
    const clientCount = listings.filter(({ entity_type }) => entity_type === 'client').length;

    usePoll(60_000);

    useEffect(() => {
        scroller.current?.scrollTo({ top: 0 });
    }, [scopeKey]);

    return (
        <Page icon={IconHome} title="Beranda" actions={canEdit && !(showsSetup && !hasData) && <AddMenu />}>
            <Sections isWide ref={scroller}>
                {showsSetup && !hasStarted && (
                    <FirstSteps
                        hasData={hasData}
                        hasMap={listings.some(({ entity_type }) => entity_type === 'subdomain')}
                        hasAlerts={setup.telegram}
                        canHide={hasInventory}
                    />
                )}
                {hasOverview && <Headline urgent={urgent} apart={apart} />}
                {glances.interruptions.length > 0 && (
                    <Section
                        title="Data bisa ketinggalan"
                        description="Layer8 tidak bisa memperbarui semuanya, jadi sebagian yang tampil di sini bisa sudah lama."
                    >
                        <Card>
                            <CardContent className="p-0">
                                <Interruptions interruptions={glances.interruptions} />
                            </CardContent>
                        </Card>
                    </Section>
                )}
                <OpenWindows windows={open_windows} />
                {hasOverview && (
                    <div className="@container">
                        <div className="grid gap-10 @[60rem]:grid-cols-[minmax(0,1fr)_22rem] @[60rem]:grid-rows-[auto_1fr]">
                            <Attention urgent={urgent} apart={apart} infoCount={inScope.length - urgent.length} />
                            <div className="flex min-w-0 flex-col gap-10 @[60rem]:col-start-2 @[60rem]:row-span-2 @[60rem]:row-start-1">
                                <Glances problems={inScope} admin_problems={apart} {...glances} />
                                <Endings
                                    endings={endings}
                                    hasSubscriptions={listings.some(
                                        (listing) => listing.entity_type === 'subscription' && includes(listing),
                                    )}
                                />
                            </div>
                            {scope ? (
                                <Recorded urgent={urgent} />
                            ) : (
                                clientCount > 1 && <ClientMap urgent={everyUrgent} endings={renewals} />
                            )}
                        </div>
                    </div>
                )}
                {showsSetup && hasStarted && <SetupSteps setup={setup} canHide={hasInventory} />}
                {!hasInventory && !showsSetup && (
                    <Empty>
                        Belum ada yang tercatat.
                        {!isAdmin && ' Isinya muncul setelah admin menghubungkan akun penyedia atau servernya.'}
                        {!isAdmin && canEdit && ' Anda juga bisa mencatatnya sendiri lewat Tambah.'}
                    </Empty>
                )}
            </Sections>
        </Page>
    );
}
