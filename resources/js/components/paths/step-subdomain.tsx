import type { Dispatch, SetStateAction } from 'react';

import { Choice, FormField } from '@/components/form-field';
import { EntitySelect } from '@/components/inventory/entity-picker';
import { lifecycleChoices } from '@/components/paths/choices';
import { ModeToggle, SkipNotice } from '@/components/paths/fields';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import type { PathWizardState } from '@/lib/path-wizard';
import type { Lifecycle } from '@/types/inventory';

interface Props {
    state: PathWizardState;
    setState: Dispatch<SetStateAction<PathWizardState>>;
    errors: Record<string, string>;
    requiresProject: boolean;
    skipNote: string;
}

export function StepSubdomain({ state, setState, errors, requiresProject, skipNote }: Props) {
    return (
        <>
            <FormField
                id="project_id"
                label={requiresProject ? 'Project *' : 'Project'}
                hint={
                    requiresProject
                        ? 'Pilih project yang Anda kelola agar semua item baru di jalur ini tersimpan di dalamnya.'
                        : 'Opsional. Semua item baru di jalur ini otomatis terhubung ke project ini.'
                }
                error={errors.project_id}
            >
                <EntitySelect
                    id="project_id"
                    type="project"
                    value={state.project_id}
                    isInvalid={Boolean(errors.project_id)}
                    onChange={(value) => setState((cur) => ({ ...cur, project_id: value }))}
                />
            </FormField>

            <ModeToggle
                value={state.subdomain.mode}
                onChange={(mode) => setState((cur) => ({ ...cur, subdomain: { ...cur.subdomain, mode } }))}
            />

            {state.subdomain.mode === 'skip' && <SkipNotice message={skipNote} />}

            {state.subdomain.mode === 'existing' && (
                <FormField id="subdomain_id" label="Pilih subdomain *" error={errors['subdomain.subdomain_id']}>
                    <EntitySelect
                        id="subdomain_id"
                        type="subdomain"
                        value={state.subdomain.subdomain_id}
                        isInvalid={Boolean(errors['subdomain.subdomain_id'])}
                        onChange={(value) =>
                            setState((cur) => ({
                                ...cur,
                                subdomain: { ...cur.subdomain, subdomain_id: value },
                            }))
                        }
                    />
                </FormField>
            )}

            {state.subdomain.mode === 'new' && (
                <>
                    <FormField
                        id="subdomain_hostname"
                        label="Nama subdomain *"
                        hint="Domain induknya dicari atau dibuat otomatis dari nama ini."
                        error={errors['subdomain.hostname']}
                    >
                        <Input
                            id="subdomain_hostname"
                            autoFocus
                            autoCapitalize="none"
                            autoComplete="off"
                            spellCheck={false}
                            placeholder="app.example.com"
                            value={state.subdomain.hostname}
                            aria-invalid={Boolean(errors['subdomain.hostname'])}
                            onChange={(event) =>
                                setState((cur) => ({
                                    ...cur,
                                    subdomain: {
                                        ...cur.subdomain,
                                        hostname: event.target.value,
                                    },
                                }))
                            }
                        />
                    </FormField>
                    <FormField id="subdomain_lifecycle" label="Status" error={errors['subdomain.details.lifecycle']}>
                        <Choice
                            id="subdomain_lifecycle"
                            value={state.subdomain.lifecycle}
                            choices={lifecycleChoices}
                            onChange={(value) =>
                                setState((cur) => ({
                                    ...cur,
                                    subdomain: {
                                        ...cur.subdomain,
                                        lifecycle: (value || 'active') as Lifecycle,
                                    },
                                }))
                            }
                        />
                    </FormField>
                    <FormField
                        id="subdomain_notes"
                        label="Catatan"
                        error={errors['subdomain.notes'] ?? errors['subdomain.details.notes']}
                    >
                        <Textarea
                            id="subdomain_notes"
                            rows={2}
                            value={state.subdomain.notes}
                            onChange={(event) =>
                                setState((cur) => ({
                                    ...cur,
                                    subdomain: {
                                        ...cur.subdomain,
                                        notes: event.target.value,
                                    },
                                }))
                            }
                        />
                    </FormField>
                </>
            )}
        </>
    );
}
