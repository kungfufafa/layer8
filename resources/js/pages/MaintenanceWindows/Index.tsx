import { router } from '@inertiajs/react';
import { IconDotsVertical, IconPencil, IconPlayerStop, IconPlus, IconTool, IconTrash } from '@tabler/icons-react';
import { useState } from 'react';

import { WindowForm } from '@/components/maintenance/window-form';
import { Page, Section, Sections } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Status } from '@/components/ui/status';
import { useNow } from '@/hooks/use-now';
import { useRole } from '@/hooks/use-role';
import { formatDateTime, zoneName } from '@/lib/inventory';
import { reachNote, stateOf, targetLabel, type WindowState } from '@/lib/maintenance';
import type { MaintenanceWindow, WindowTargets } from '@/types/maintenance';

interface Props {
    windows: MaintenanceWindow[];
    targets: WindowTargets;
    can_mute_everything: boolean;
    longest_days: number;
    /** When the server answered, which the page's clock never falls behind. */
    now: string;
}

const kinds = { client: 'Klien', project: 'Project', compute_node: 'Server' };

export default function Index({ windows, targets, can_mute_everything, longest_days, now: answeredAt }: Props) {
    const now = useNow(15_000, answeredAt);
    const { canEdit } = useRole();
    const [editing, setEditing] = useState<MaintenanceWindow | 'new' | null>(null);
    const canAdd = can_mute_everything || Object.values(targets).some((choices) => choices.length > 0);
    const inState = (state: WindowState) => windows.filter((window) => stateOf(window, now) === state);
    const list = (state: WindowState, empty: string) => (
        <WindowList windows={inState(state)} state={state} empty={empty} onEdit={setEditing} />
    );

    return (
        <Page
            icon={IconTool}
            title="Pemeliharaan"
            actions={
                canAdd && (
                    <Button size="sm" onClick={() => setEditing('new')}>
                        <IconPlus /> Tambah
                    </Button>
                )
            }
        >
            <Sections>
                <Section
                    title="Sedang berjalan"
                    description={`Peringatan tentang yang dicakupnya tidak dikirim sampai selesai. Setelah itu, yang masih bermasalah dikabari sekali.${canEdit ? '' : ' Yang mengaturnya admin, dan editor untuk yang boleh diubahnya.'} Jam dalam ${zoneName()}.`}
                >
                    {list('open', 'Tidak ada pemeliharaan yang sedang berjalan.')}
                </Section>
                <Section title="Terjadwal" description="Mulai membisukan pada jam mulainya.">
                    {list('planned', 'Belum ada yang dijadwalkan.')}
                </Section>
                <Section title="Selesai" description="Tujuh hari terakhir.">
                    {list('over', 'Belum ada yang selesai.')}
                </Section>
            </Sections>
            {editing && (
                <WindowForm
                    changing={editing === 'new' ? undefined : editing}
                    targets={targets}
                    canMuteEverything={can_mute_everything}
                    longestDays={longest_days}
                    onClose={() => setEditing(null)}
                />
            )}
        </Page>
    );
}

interface ListProps {
    windows: MaintenanceWindow[];
    state: WindowState;
    empty: string;
    onEdit: (window: MaintenanceWindow) => void;
}

function WindowList({ windows, state, empty, onEdit }: ListProps) {
    return (
        <Card>
            <CardContent className="p-0">
                {windows.length > 0 ? (
                    <ul className="divide-y">
                        {windows.map((window) => (
                            <WindowRow key={window.id} window={window} state={state} onEdit={() => onEdit(window)} />
                        ))}
                    </ul>
                ) : (
                    <p className="px-4 py-2.5 text-muted-foreground">{empty}</p>
                )}
            </CardContent>
        </Card>
    );
}

function WindowRow({ window, state, onEdit }: { window: MaintenanceWindow; state: WindowState; onEdit: () => void }) {
    const [refusal, setRefusal] = useState<string | null>(null);
    const { target, starts_at, ends_at, reason, author, may_change } = window;
    const note = reachNote(window);

    const end = () => {
        setRefusal(null);
        const timezone = encodeURIComponent(Intl.DateTimeFormat().resolvedOptions().timeZone);
        router.delete(`/maintenance-windows/${window.id}?timezone=${timezone}`, {
            preserveScroll: true,
            onError: (errors) => setRefusal(Object.values(errors).join(' ')),
        });
    };

    return (
        <li aria-label={targetLabel(window)} className="flex flex-wrap items-center gap-x-3 gap-y-1 py-2.5 pr-2 pl-3">
            <div className="min-w-0 flex-1 basis-56">
                <p className="truncate font-medium">
                    {target?.label ? `${kinds[target.entity_type]} · ${target.label}` : targetLabel(window)}
                </p>
                <p className="text-xs text-muted-foreground">
                    {formatDateTime(starts_at)} – {formatDateTime(ends_at)}
                    {author && ` · oleh ${author}`}
                </p>
                {reason && <p className="text-xs wrap-anywhere text-foreground-secondary">{reason}</p>}
                {note && <p className="text-xs wrap-anywhere text-foreground-secondary">{note}</p>}
                {refusal && (
                    <p role="alert" className="text-xs wrap-anywhere text-destructive">
                        {refusal}
                    </p>
                )}
            </div>
            <div className="ml-auto flex items-center gap-3">
                {state === 'open' && window.reach !== 'nothing' && <Status color="orange">Dibisukan</Status>}
                {may_change && state !== 'over' && (
                    <DropdownMenu>
                        <DropdownMenuTrigger
                            render={
                                <Button variant="ghost" size="icon-sm" aria-label={`Atur ${targetLabel(window)}`} />
                            }
                        >
                            <IconDotsVertical />
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end" className="w-auto">
                            <DropdownMenuItem onClick={onEdit}>
                                <IconPencil /> Ubah
                            </DropdownMenuItem>
                            <DropdownMenuItem onClick={end}>
                                {state === 'open' ? (
                                    <>
                                        <IconPlayerStop /> Akhiri sekarang
                                    </>
                                ) : (
                                    <>
                                        <IconTrash /> Batalkan
                                    </>
                                )}
                            </DropdownMenuItem>
                        </DropdownMenuContent>
                    </DropdownMenu>
                )}
            </div>
        </li>
    );
}
