import { router, usePage } from '@inertiajs/react';
import { IconDotsVertical, IconPencil, IconPlayerStop, IconPlus, IconTool, IconTrash } from '@tabler/icons-react';
import { type ComponentProps, useEffect, useState } from 'react';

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
import { reachNote, stateOf, targetLabel } from '@/lib/maintenance';
import { pathOf, queryOf } from '@/lib/navigation';
import type { MaintenanceWindow, WindowState, WindowTargets } from '@/types/maintenance';

interface Props {
    windows: MaintenanceWindow[];
    targets: WindowTargets;
    can_mute_everything: boolean;
    longest_days: number;
}

const kinds = { client: 'Klien', project: 'Project', compute_node: 'Server' };

/** What the form is open for: a window to change, or else a new one, which a link may have filled in. */
type OpenForm = Pick<ComponentProps<typeof WindowForm>, 'changing' | 'suggested'>;

/** The form that a link such as `?add&target=project:3&reason=...` opens. */
function askedFor(url: string): OpenForm | null {
    const query = queryOf(url);

    return query.has('add')
        ? { suggested: { target: query.get('target') ?? undefined, reason: query.get('reason') ?? undefined } }
        : null;
}

export default function Index({ windows, targets, can_mute_everything, longest_days }: Props) {
    const now = useNow();
    const { canEdit } = useRole();
    const { url } = usePage();
    const canAdd = can_mute_everything || Object.values(targets).some((choices) => choices.length > 0);
    const [form, setForm] = useState(() => (canAdd ? askedFor(url) : null));
    const inState = (state: WindowState) => windows.filter((window) => stateOf(window, now) === state);
    const list = (state: WindowState, empty: string) => (
        <WindowList windows={inState(state)} state={state} empty={empty} onEdit={(changing) => setForm({ changing })} />
    );

    // Otherwise the form would open again after going back or reloading...
    useEffect(() => {
        if (form) {
            router.replace({ url: pathOf(url), preserveState: true, preserveScroll: true });
        }
    }, []);

    return (
        <Page
            icon={IconTool}
            title="Pemeliharaan"
            actions={
                canAdd && (
                    <Button size="sm" onClick={() => setForm({})}>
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
            {form && (
                <WindowForm
                    {...form}
                    targets={targets}
                    canMuteEverything={can_mute_everything}
                    longestDays={longest_days}
                    onClose={() => setForm(null)}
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
