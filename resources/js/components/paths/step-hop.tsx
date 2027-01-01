import { IconPlus, IconTrash } from '@tabler/icons-react';
import type { Dispatch, SetStateAction } from 'react';

import { Choice, FormField } from '@/components/form-field';
import { EntitySelect } from '@/components/inventory/entity-picker';
import { hopCategoryChoices, protocolChoices, tlsModeChoices } from '@/components/paths/choices';
import { KindChoice, ModeToggle, SkipNotice } from '@/components/paths/fields';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import {
    blankHopEntry,
    type DuplicateDraft,
    type HopEntryState,
    type PathWizardState,
    type WizardOptions,
} from '@/lib/path-wizard';

interface Props {
    state: PathWizardState;
    setState: Dispatch<SetStateAction<PathWizardState>>;
    errors: Record<string, string>;
    skipNote: string;
    duplicate: DuplicateDraft | null;
    options: WizardOptions;
}

export function StepHop({ state, setState, errors, skipNote, duplicate, options }: Props) {
    const updateHop = (index: number, patch: Partial<HopEntryState>) => {
        setState((current) => ({
            ...current,
            hop: {
                ...current.hop,
                hops: current.hop.hops.map((entry, idx) => (idx === index ? { ...entry, ...patch } : entry)),
            },
        }));
    };

    const pickExistingHop = (index: number, hopId: number | null) => {
        const matchingListeners = hopId ? options.listeners.filter((listener) => listener.hop_id === hopId) : [];
        const preferred =
            matchingListeners.find(
                (listener) => state.ip.mode === 'existing' && state.ip.ip_id && listener.ip_id === state.ip.ip_id,
            ) ??
            matchingListeners.find((listener) => listener.port === 443) ??
            matchingListeners[0] ??
            null;

        updateHop(index, {
            hop_id: hopId,
            listener_id: preferred?.id ?? null,
            create_listener: Boolean(hopId && matchingListeners.length === 0),
        });
    };

    return (
        <>
            <ModeToggle
                value={state.hop.mode}
                newLabel={duplicate ? 'Buat hop baru' : 'Buat baru'}
                onChange={(mode) =>
                    setState((cur) => {
                        if (mode === 'skip') {
                            return { ...cur, hop: { ...cur.hop, mode: 'skip' } };
                        }
                        const hops =
                            cur.hop.hops.length > 0
                                ? cur.hop.hops.map((entry, idx) => (idx === 0 ? { ...entry, mode } : entry))
                                : [{ ...blankHopEntry(), mode }];
                        return { ...cur, hop: { mode, hops } };
                    })
                }
            />

            {state.hop.mode === 'skip' && <SkipNotice message={skipNote} />}

            {state.hop.mode !== 'skip' && (
                <div className="flex flex-col gap-4">
                    {state.hop.hops.map((entry, index) => {
                        const prefix = `hop.hops.${index}`;
                        const hopListeners = entry.hop_id
                            ? options.listeners.filter((listener) => listener.hop_id === entry.hop_id)
                            : [];
                        const listenerChoices = Object.fromEntries(
                            hopListeners.map((listener) => {
                                const ip = options.ips.find((item) => item.id === listener.ip_id);
                                const addr = ip ? `${ip.address}` : 'Semua IP';
                                const port = listener.port ? `:${listener.port}` : '';
                                return [String(listener.id), `${addr}${port} (${listener.protocol.toUpperCase()})`];
                            }),
                        );

                        return (
                            <div
                                key={index}
                                className="flex flex-col gap-3 rounded-lg border border-border-light bg-background-secondary/40 p-3"
                            >
                                {state.hop.hops.length > 1 && (
                                    <div className="flex flex-wrap items-center justify-between gap-2">
                                        <span className="text-xs font-medium">Hop {index + 1}</span>
                                        <div className="flex items-center gap-1.5">
                                            <Button
                                                type="button"
                                                size="sm"
                                                variant={entry.mode === 'existing' ? 'default' : 'outline'}
                                                onClick={() => updateHop(index, { mode: 'existing' })}
                                            >
                                                Pakai yang ada
                                            </Button>
                                            <Button
                                                type="button"
                                                size="sm"
                                                variant={entry.mode === 'new' ? 'default' : 'outline'}
                                                onClick={() => updateHop(index, { mode: 'new' })}
                                            >
                                                Buat baru
                                            </Button>
                                            <Button
                                                type="button"
                                                size="icon-sm"
                                                variant="ghost"
                                                aria-label={`Hapus hop ${index + 1}`}
                                                onClick={() =>
                                                    setState((cur) => ({
                                                        ...cur,
                                                        hop: {
                                                            ...cur.hop,
                                                            hops: cur.hop.hops.filter((_, idx) => idx !== index),
                                                        },
                                                    }))
                                                }
                                            >
                                                <IconTrash className="size-4" />
                                            </Button>
                                        </div>
                                    </div>
                                )}

                                {entry.mode === 'existing' ? (
                                    <>
                                        <FormField
                                            id={`hop_${index}_id`}
                                            label="Pilih hop / proxy *"
                                            error={errors[`${prefix}.hop_id`]}
                                        >
                                            <EntitySelect
                                                id={`hop_${index}_id`}
                                                type="hop"
                                                value={entry.hop_id}
                                                isInvalid={Boolean(errors[`${prefix}.hop_id`])}
                                                onChange={(value) => pickExistingHop(index, value)}
                                            />
                                        </FormField>

                                        {entry.hop_id && hopListeners.length > 0 && (
                                            <label className="flex cursor-pointer items-center gap-2 text-xs">
                                                <Checkbox
                                                    checked={entry.create_listener}
                                                    onCheckedChange={(checked) =>
                                                        updateHop(index, {
                                                            create_listener: Boolean(checked),
                                                        })
                                                    }
                                                />
                                                Buat listener baru di hop ini
                                            </label>
                                        )}

                                        {entry.hop_id && !entry.create_listener && hopListeners.length > 0 ? (
                                            <FormField
                                                id={`hop_${index}_listener_id`}
                                                label="Listener *"
                                                error={errors[`${prefix}.listener_id`]}
                                            >
                                                <Choice
                                                    id={`hop_${index}_listener_id`}
                                                    value={entry.listener_id ? String(entry.listener_id) : ''}
                                                    choices={listenerChoices}
                                                    onChange={(value) =>
                                                        updateHop(index, {
                                                            listener_id: value ? Number(value) : null,
                                                        })
                                                    }
                                                />
                                            </FormField>
                                        ) : (
                                            entry.hop_id && (
                                                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                                                    <FormField
                                                        id={`hop_${index}_port`}
                                                        label="Port listener"
                                                        error={errors[`${prefix}.port`]}
                                                    >
                                                        <Input
                                                            id={`hop_${index}_port`}
                                                            inputMode="numeric"
                                                            placeholder="443"
                                                            value={entry.port}
                                                            onChange={(event) =>
                                                                updateHop(index, {
                                                                    port: event.target.value.replace(/\D/g, ''),
                                                                })
                                                            }
                                                        />
                                                    </FormField>
                                                    <FormField
                                                        id={`hop_${index}_protocol`}
                                                        label="Protokol"
                                                        error={errors[`${prefix}.protocol`]}
                                                    >
                                                        <Choice
                                                            id={`hop_${index}_protocol`}
                                                            value={entry.protocol}
                                                            choices={protocolChoices}
                                                            onChange={(value) =>
                                                                updateHop(index, {
                                                                    protocol: value || 'tcp',
                                                                })
                                                            }
                                                        />
                                                    </FormField>
                                                </div>
                                            )
                                        )}
                                    </>
                                ) : (
                                    <>
                                        <FormField
                                            id={`hop_${index}_name`}
                                            label="Nama hop *"
                                            error={errors[`${prefix}.name`]}
                                        >
                                            <Input
                                                id={`hop_${index}_name`}
                                                placeholder="nginx-proxy"
                                                value={entry.name}
                                                aria-invalid={Boolean(errors[`${prefix}.name`])}
                                                onChange={(event) =>
                                                    updateHop(index, {
                                                        name: event.target.value,
                                                    })
                                                }
                                            />
                                        </FormField>
                                        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                                            <FormField
                                                id={`hop_${index}_category`}
                                                label="Kategori *"
                                                error={errors[`${prefix}.category`]}
                                            >
                                                <Choice
                                                    id={`hop_${index}_category`}
                                                    value={entry.category}
                                                    choices={hopCategoryChoices}
                                                    onChange={(value) =>
                                                        updateHop(index, {
                                                            category: value || 'proxy',
                                                        })
                                                    }
                                                />
                                            </FormField>
                                            <FormField
                                                id={`hop_${index}_kind`}
                                                label="Jenis"
                                                error={errors[`${prefix}.kind`]}
                                            >
                                                <KindChoice
                                                    id={`hop_${index}_kind`}
                                                    category="hop"
                                                    value={entry.kind}
                                                    blank="Pilih jenis"
                                                    onChange={(value) => updateHop(index, { kind: value })}
                                                />
                                            </FormField>
                                        </div>
                                        <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                                            <FormField
                                                id={`hop_${index}_port`}
                                                label="Port listener"
                                                error={errors[`${prefix}.port`]}
                                            >
                                                <Input
                                                    id={`hop_${index}_port`}
                                                    inputMode="numeric"
                                                    placeholder="443"
                                                    value={entry.port}
                                                    onChange={(event) =>
                                                        updateHop(index, {
                                                            port: event.target.value.replace(/\D/g, ''),
                                                        })
                                                    }
                                                />
                                            </FormField>
                                            <FormField
                                                id={`hop_${index}_protocol`}
                                                label="Protokol"
                                                error={errors[`${prefix}.protocol`]}
                                            >
                                                <Choice
                                                    id={`hop_${index}_protocol`}
                                                    value={entry.protocol}
                                                    choices={protocolChoices}
                                                    onChange={(value) =>
                                                        updateHop(index, {
                                                            protocol: value || 'tcp',
                                                        })
                                                    }
                                                />
                                            </FormField>
                                            <FormField
                                                id={`hop_${index}_tls_mode`}
                                                label="HTTPS"
                                                error={errors[`${prefix}.tls_mode`]}
                                            >
                                                <Choice
                                                    id={`hop_${index}_tls_mode`}
                                                    value={entry.tls_mode}
                                                    choices={tlsModeChoices}
                                                    blank="Belum diketahui"
                                                    onChange={(value) =>
                                                        updateHop(index, {
                                                            tls_mode: value,
                                                        })
                                                    }
                                                />
                                            </FormField>
                                        </div>
                                        <label className="flex cursor-pointer items-center gap-2 text-xs">
                                            <Checkbox
                                                checked={entry.runs_on_server}
                                                onCheckedChange={(checked) =>
                                                    updateHop(index, {
                                                        runs_on_server: Boolean(checked),
                                                    })
                                                }
                                            />
                                            Hop ini berjalan di server pada langkah 5
                                        </label>
                                    </>
                                )}

                                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                                    <FormField
                                        id={`hop_${index}_match_path`}
                                        label="Path aturan (opsional)"
                                        hint="Kosongkan untuk semua path, atau isi mulai dengan /."
                                        error={errors[`${prefix}.match_path`]}
                                    >
                                        <Input
                                            id={`hop_${index}_match_path`}
                                            placeholder="/api"
                                            value={entry.match_path}
                                            aria-invalid={Boolean(errors[`${prefix}.match_path`])}
                                            onChange={(event) =>
                                                updateHop(index, {
                                                    match_path: event.target.value,
                                                })
                                            }
                                        />
                                    </FormField>
                                    <FormField
                                        id={`hop_${index}_target_port`}
                                        label="Port tujuan (opsional)"
                                        hint="Kosongkan agar otomatis mengikuti port workload."
                                        error={errors[`${prefix}.target_port`]}
                                    >
                                        <Input
                                            id={`hop_${index}_target_port`}
                                            inputMode="numeric"
                                            placeholder="8080"
                                            value={entry.target_port}
                                            aria-invalid={Boolean(errors[`${prefix}.target_port`])}
                                            onChange={(event) =>
                                                updateHop(index, {
                                                    target_port: event.target.value.replace(/\D/g, ''),
                                                })
                                            }
                                        />
                                    </FormField>
                                </div>
                            </div>
                        );
                    })}

                    <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        className="self-start"
                        onClick={() =>
                            setState((cur) => ({
                                ...cur,
                                hop: {
                                    ...cur.hop,
                                    hops: [...cur.hop.hops, blankHopEntry()],
                                },
                            }))
                        }
                    >
                        <IconPlus /> Tambah hop lanjutan
                    </Button>
                </div>
            )}
        </>
    );
}
