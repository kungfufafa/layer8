import type { Dispatch, SetStateAction } from 'react';

import { Choice, FormField } from '@/components/form-field';
import { EntitySelect } from '@/components/inventory/entity-picker';
import { computeCategoryChoices, hostTypeChoices, ownershipChoices } from '@/components/paths/choices';
import { ModeToggle, SkipNotice } from '@/components/paths/fields';
import { Input } from '@/components/ui/input';
import type { DuplicateDraft, PathWizardState } from '@/lib/path-wizard';

interface Props {
    state: PathWizardState;
    setState: Dispatch<SetStateAction<PathWizardState>>;
    errors: Record<string, string>;
    skipNote: string;
    duplicate: DuplicateDraft | null;
}

export function StepServer({ state, setState, errors, skipNote, duplicate }: Props) {
    return (
        <>
            <ModeToggle
                value={state.server.mode}
                newLabel={duplicate ? 'Buat server baru' : 'Buat baru'}
                onChange={(mode) => setState((cur) => ({ ...cur, server: { ...cur.server, mode } }))}
            />

            {state.server.mode === 'skip' && <SkipNotice message={skipNote} />}

            {state.server.mode === 'existing' && (
                <FormField id="compute_node_id" label="Pilih server *" error={errors['server.compute_node_id']}>
                    <EntitySelect
                        id="compute_node_id"
                        type="compute_node"
                        value={state.server.compute_node_id}
                        isInvalid={Boolean(errors['server.compute_node_id'])}
                        onChange={(value) =>
                            setState((cur) => ({
                                ...cur,
                                server: { ...cur.server, compute_node_id: value },
                            }))
                        }
                    />
                </FormField>
            )}

            {state.server.mode === 'new' && (
                <>
                    <FormField id="server_name" label="Nama server *" error={errors['server.name']}>
                        <Input
                            id="server_name"
                            placeholder="vm-app-1"
                            value={state.server.name}
                            aria-invalid={Boolean(errors['server.name'])}
                            onChange={(event) =>
                                setState((cur) => ({
                                    ...cur,
                                    server: { ...cur.server, name: event.target.value },
                                }))
                            }
                        />
                    </FormField>
                    <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                        <FormField id="server_category" label="Kategori *" error={errors['server.category']}>
                            <Choice
                                id="server_category"
                                value={state.server.category}
                                choices={computeCategoryChoices}
                                onChange={(value) =>
                                    setState((cur) => ({
                                        ...cur,
                                        server: {
                                            ...cur.server,
                                            category: value || 'host',
                                        },
                                    }))
                                }
                            />
                        </FormField>
                        <FormField id="server_host_type" label="Jenis host" error={errors['server.host_type']}>
                            <Choice
                                id="server_host_type"
                                value={state.server.host_type}
                                choices={hostTypeChoices}
                                blank="Belum diketahui"
                                onChange={(value) =>
                                    setState((cur) => ({
                                        ...cur,
                                        server: { ...cur.server, host_type: value },
                                    }))
                                }
                            />
                        </FormField>
                    </div>
                    <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                        <FormField
                            id="server_environment_id"
                            label="Environment"
                            error={errors['server.environment_id']}
                        >
                            <EntitySelect
                                id="server_environment_id"
                                type="environment"
                                value={state.server.environment_id}
                                isInvalid={Boolean(errors['server.environment_id'])}
                                onChange={(value) =>
                                    setState((cur) => ({
                                        ...cur,
                                        server: { ...cur.server, environment_id: value },
                                    }))
                                }
                            />
                        </FormField>
                        <FormField id="server_ownership" label="Kepemilikan" error={errors['server.ownership']}>
                            <Choice
                                id="server_ownership"
                                value={state.server.ownership}
                                choices={ownershipChoices}
                                blank="Belum diketahui"
                                onChange={(value) =>
                                    setState((cur) => ({
                                        ...cur,
                                        server: { ...cur.server, ownership: value },
                                    }))
                                }
                            />
                        </FormField>
                    </div>
                    <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                        <FormField id="server_site" label="Lokasi sendiri" error={errors['server.site']}>
                            <Input
                                id="server_site"
                                placeholder="Ruang server kantor"
                                value={state.server.site}
                                onChange={(event) =>
                                    setState((cur) => ({
                                        ...cur,
                                        server: { ...cur.server, site: event.target.value },
                                    }))
                                }
                            />
                        </FormField>
                        <FormField id="server_location" label="Region provider" error={errors['server.location']}>
                            <Input
                                id="server_location"
                                placeholder="Jakarta"
                                value={state.server.location}
                                onChange={(event) =>
                                    setState((cur) => ({
                                        ...cur,
                                        server: {
                                            ...cur.server,
                                            location: event.target.value,
                                        },
                                    }))
                                }
                            />
                        </FormField>
                    </div>
                    <FormField id="server_provider_id" label="Provider" error={errors['server.provider_id']}>
                        <EntitySelect
                            id="server_provider_id"
                            type="provider"
                            value={state.server.provider_id}
                            isInvalid={Boolean(errors['server.provider_id'])}
                            onChange={(value) =>
                                setState((cur) => ({
                                    ...cur,
                                    server: { ...cur.server, provider_id: value },
                                }))
                            }
                        />
                    </FormField>
                </>
            )}
        </>
    );
}
