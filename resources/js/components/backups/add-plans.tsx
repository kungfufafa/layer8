import { router, useForm, usePage } from '@inertiajs/react';
import { IconRefresh } from '@tabler/icons-react';
import { cn } from 'cn';
import { type SubmitEvent, useEffect, useState } from 'react';

import { defaultSchedule, ScheduleFields } from '@/components/backups/schedule-fields';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { kinds } from '@/lib/backups';
import { connectionFailures } from '@/lib/differences';
import { formatSize } from '@/lib/inventory';
import type { Destination, FoundServer, FoundStore } from '@/types/backups';

const keyOf = ({ compute_node_id }: FoundServer, { engine, container }: FoundStore) =>
    [compute_node_id, engine, container].join('/');

const canChoose = ({ version, is_planned, databases }: FoundStore) =>
    version !== null && !is_planned && databases.length > 0;

function describe({ version, databases, is_planned }: FoundStore) {
    if (is_planned) {
        return 'Sudah di-backup';
    }

    if (version === null) {
        return 'Layer8 tidak diizinkan masuk. Hubungkan servernya sebagai root, atau dengan user yang boleh sudo tanpa password.';
    }

    if (databases.length === 0) {
        return 'Belum ada databasenya';
    }

    const size = databases.reduce((total, database) => total + database.size, 0);

    return `${databases.map(({ name }) => name).join(', ')} · ${formatSize(size)}`;
}

interface Props {
    destinations: Destination[];
    onClose: () => void;
    /** Once they were saved. */
    onSaved: () => void;
}

export function AddPlans({ destinations, onClose, onSaved }: Props) {
    const { found } = usePage().props as { found?: FoundServer[] };
    const [isSearching, setIsSearching] = useState(false);
    const [excluded, setExcluded] = useState<string[]>([]);
    const { data, setData, transform, errors, processing, post } = useForm({ schedule: defaultSchedule(destinations) });
    const messages = errors as Partial<Record<string, string>>;

    const search = () =>
        router.reload({
            only: ['found'],
            onStart: () => setIsSearching(true),
            onFinish: () => setIsSearching(false),
        });

    useEffect(search, []);

    const chosen = (found ?? []).flatMap((server) =>
        server.stores
            .filter((store) => canChoose(store) && !excluded.includes(keyOf(server, store)))
            .map(({ engine, container, kind }) => ({
                compute_node_id: server.compute_node_id,
                engine,
                container,
                kind,
            })),
    );
    const isReady = found !== undefined && !isSearching;

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        transform((current) => ({ ...current, stores: chosen }));
        post('/backup-plans', { preserveScroll: true, onSuccess: onSaved });
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false} className="sm:max-w-[480px]">
                <DialogHeader>
                    <DialogTitle>Tambah database</DialogTitle>
                    <DialogDescription>
                        Dicari langsung di server yang terhubung, termasuk di dalam Docker. Password databasenya tidak
                        diminta.
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex flex-col gap-4">
                    <div className="flex flex-col gap-3 rounded-md border p-3">
                        {isReady ? (
                            found.map((server) => (
                                <fieldset key={server.compute_node_id} className="flex flex-col gap-2">
                                    <legend className="mb-2 text-xs font-medium text-muted-foreground">
                                        {server.server}
                                    </legend>
                                    {server.failure && (
                                        <p className="text-xs text-destructive">{connectionFailures[server.failure]}</p>
                                    )}
                                    {!server.failure && server.stores.length === 0 && (
                                        <p className="text-xs text-muted-foreground">
                                            Tidak ada PostgreSQL, MySQL, atau MariaDB di sini.
                                        </p>
                                    )}
                                    {server.stores.map((store) => {
                                        const key = keyOf(server, store);

                                        return (
                                            <label
                                                key={key}
                                                className={cn(
                                                    'flex items-start gap-2',
                                                    !canChoose(store) && 'text-muted-foreground',
                                                )}
                                            >
                                                <Checkbox
                                                    className="mt-0.5"
                                                    disabled={!canChoose(store)}
                                                    checked={canChoose(store) && !excluded.includes(key)}
                                                    onCheckedChange={(isChosen) =>
                                                        setExcluded((current) =>
                                                            isChosen
                                                                ? current.filter((other) => other !== key)
                                                                : [...current, key],
                                                        )
                                                    }
                                                />
                                                <span className="min-w-0">
                                                    {kinds[store.kind]}
                                                    {store.container && ` di container ${store.container}`}
                                                    <span className="block text-xs wrap-anywhere text-muted-foreground">
                                                        {describe(store)}
                                                    </span>
                                                </span>
                                            </label>
                                        );
                                    })}
                                </fieldset>
                            ))
                        ) : (
                            <p className="flex items-center gap-2 text-muted-foreground">
                                <IconRefresh className="size-4 animate-spin" /> Mencari database di server Anda...
                            </p>
                        )}
                    </div>
                    {messages.stores && <p className="text-xs text-destructive">{messages.stores}</p>}
                    <ScheduleFields
                        schedule={data.schedule}
                        destinations={destinations}
                        errors={Object.fromEntries(
                            Object.entries(messages).map(([field, message]) => [
                                field.replace(/^schedule\./, ''),
                                message,
                            ]),
                        )}
                        onChange={(changes) =>
                            setData((current) => ({ schedule: { ...current.schedule, ...changes } }))
                        }
                    />
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing || !isReady || chosen.length === 0}>
                            Mulai backup
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
