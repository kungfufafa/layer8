import type { Dispatch, SetStateAction } from 'react';

import { Choice, FormField } from '@/components/form-field';
import { EntitySelect } from '@/components/inventory/entity-picker';
import { roleChoices, tierChoices } from '@/components/paths/choices';
import { KindChoice, ModeToggle, SkipNotice } from '@/components/paths/fields';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import type { DuplicateDraft, PathWizardState, WizardOptions } from '@/lib/path-wizard';

interface Props {
    state: PathWizardState;
    setState: Dispatch<SetStateAction<PathWizardState>>;
    errors: Record<string, string>;
    skipNote: string;
    duplicate: DuplicateDraft | null;
    options: WizardOptions;
    workloadChoices: Record<string, string>;
    deploymentsForApp: WizardOptions['deployments'];
    deploymentChoices: Record<string, string>;
    currentHost: string | null;
    suggestedServiceName: string;
}

export function StepApp({
    state,
    setState,
    errors,
    skipNote,
    duplicate,
    options,
    workloadChoices,
    deploymentsForApp,
    deploymentChoices,
    currentHost,
    suggestedServiceName,
}: Props) {
    return (
        <>
            <ModeToggle
                value={state.app.mode}
                newLabel={duplicate ? 'Buat salinan aplikasi' : 'Buat baru'}
                existingLabel="Pakai workload yang ada"
                onChange={(mode) => setState((cur) => ({ ...cur, app: { ...cur.app, mode } }))}
            />

            {state.app.mode === 'skip' && <SkipNotice message={skipNote} />}

            {state.app.mode === 'existing' && (
                <FormField id="workload_id" label="Pilih workload *" error={errors['app.workload_id']}>
                    <Choice
                        id="workload_id"
                        value={state.app.workload_id ? String(state.app.workload_id) : ''}
                        choices={workloadChoices}
                        blank="Pilih workload"
                        onChange={(value) =>
                            setState((cur) => ({
                                ...cur,
                                app: {
                                    ...cur.app,
                                    workload_id: value ? Number(value) : null,
                                },
                            }))
                        }
                    />
                </FormField>
            )}

            {state.app.mode === 'new' && (
                <>
                    {options.apps.length > 0 && (
                        <label className="flex cursor-pointer items-center gap-2 text-xs">
                            <Checkbox
                                checked={state.app.use_existing_app}
                                onCheckedChange={(checked) =>
                                    setState((cur) => ({
                                        ...cur,
                                        app: {
                                            ...cur.app,
                                            use_existing_app: Boolean(checked),
                                            deployment_id: null,
                                        },
                                    }))
                                }
                            />
                            Tambahkan deployment / workload ke aplikasi yang sudah ada
                        </label>
                    )}

                    {state.app.use_existing_app ? (
                        <>
                            <FormField id="app_id" label="Pilih aplikasi *" error={errors['app.app_id']}>
                                <EntitySelect
                                    id="app_id"
                                    type="app"
                                    value={state.app.app_id}
                                    isInvalid={Boolean(errors['app.app_id'])}
                                    onChange={(value) =>
                                        setState((cur) => ({
                                            ...cur,
                                            app: {
                                                ...cur.app,
                                                app_id: value,
                                                deployment_id: null,
                                            },
                                        }))
                                    }
                                />
                            </FormField>
                            {deploymentsForApp.length > 0 && (
                                <FormField
                                    id="deployment_id"
                                    label="Deployment yang sudah ada (opsional)"
                                    hint="Kosongkan untuk membuat deployment baru."
                                    error={errors['app.deployment_id']}
                                >
                                    <Choice
                                        id="deployment_id"
                                        value={state.app.deployment_id ? String(state.app.deployment_id) : ''}
                                        choices={deploymentChoices}
                                        blank="Buat deployment baru"
                                        onChange={(value) =>
                                            setState((cur) => ({
                                                ...cur,
                                                app: {
                                                    ...cur.app,
                                                    deployment_id: value ? Number(value) : null,
                                                },
                                            }))
                                        }
                                    />
                                </FormField>
                            )}
                        </>
                    ) : (
                        <>
                            <FormField
                                id="app_service_name"
                                label="Nama layanan *"
                                hint={
                                    currentHost
                                        ? 'Otomatis mengikuti nama subdomain jika tidak diubah.'
                                        : 'Pakai nama subdomain agar mudah dikenali.'
                                }
                                error={errors['app.service_name']}
                            >
                                <Input
                                    id="app_service_name"
                                    placeholder="app.example.com"
                                    value={suggestedServiceName}
                                    aria-invalid={Boolean(errors['app.service_name'])}
                                    onChange={(event) =>
                                        setState((cur) => ({
                                            ...cur,
                                            app: {
                                                ...cur.app,
                                                service_name: event.target.value,
                                                serviceNameTouched: true,
                                            },
                                        }))
                                    }
                                />
                            </FormField>
                            <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                                <FormField
                                    id="app_framework_kind"
                                    label="Framework"
                                    error={errors['app.framework_kind']}
                                >
                                    <KindChoice
                                        id="app_framework_kind"
                                        category="framework"
                                        value={state.app.framework_kind}
                                        blank="Pilih framework"
                                        onChange={(value) =>
                                            setState((cur) => ({
                                                ...cur,
                                                app: { ...cur.app, framework_kind: value },
                                            }))
                                        }
                                    />
                                </FormField>
                                <FormField id="app_tier" label="Tier" error={errors['app.tier']}>
                                    <Choice
                                        id="app_tier"
                                        value={state.app.tier}
                                        choices={tierChoices}
                                        blank="Belum diketahui"
                                        onChange={(value) =>
                                            setState((cur) => ({
                                                ...cur,
                                                app: { ...cur.app, tier: value },
                                            }))
                                        }
                                    />
                                </FormField>
                            </div>
                        </>
                    )}

                    {!(state.app.use_existing_app && state.app.deployment_id) && (
                        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                            <FormField
                                id="app_environment_id"
                                label="Environment *"
                                error={errors['app.environment_id'] ?? errors['app.app_id']}
                            >
                                <EntitySelect
                                    id="app_environment_id"
                                    type="environment"
                                    value={state.app.environment_id}
                                    isInvalid={Boolean(errors['app.environment_id'] || errors['app.app_id'])}
                                    onChange={(value) =>
                                        setState((cur) => ({
                                            ...cur,
                                            app: { ...cur.app, environment_id: value },
                                        }))
                                    }
                                />
                            </FormField>
                            <FormField
                                id="app_location"
                                label="Lokasi deployment (opsional)"
                                error={errors['app.location']}
                            >
                                <Input
                                    id="app_location"
                                    value={state.app.location}
                                    onChange={(event) =>
                                        setState((cur) => ({
                                            ...cur,
                                            app: {
                                                ...cur.app,
                                                location: event.target.value,
                                            },
                                        }))
                                    }
                                />
                            </FormField>
                        </div>
                    )}

                    <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                        <FormField id="app_role" label="Peran workload *" error={errors['app.role']}>
                            <Choice
                                id="app_role"
                                value={state.app.role}
                                choices={roleChoices}
                                onChange={(value) =>
                                    setState((cur) => ({
                                        ...cur,
                                        app: { ...cur.app, role: value || 'web' },
                                    }))
                                }
                            />
                        </FormField>
                        <FormField id="app_runtime_kind" label="Runtime" error={errors['app.runtime_kind']}>
                            <KindChoice
                                id="app_runtime_kind"
                                category="runtime"
                                value={state.app.runtime_kind}
                                blank="Pilih runtime"
                                onChange={(value) =>
                                    setState((cur) => ({
                                        ...cur,
                                        app: { ...cur.app, runtime_kind: value },
                                    }))
                                }
                            />
                        </FormField>
                        <FormField id="app_listen_port" label="Port" error={errors['app.listen_port']}>
                            <Input
                                id="app_listen_port"
                                inputMode="numeric"
                                placeholder="8080"
                                value={state.app.listen_port}
                                aria-invalid={Boolean(errors['app.listen_port'])}
                                onChange={(event) =>
                                    setState((cur) => ({
                                        ...cur,
                                        app: {
                                            ...cur.app,
                                            listen_port: event.target.value.replace(/\D/g, ''),
                                        },
                                    }))
                                }
                            />
                        </FormField>
                    </div>
                </>
            )}

            <p className="text-xs text-muted-foreground">
                Belum ada yang disimpan sampai Anda menekan Simpan jalur. Semua langkah akan disimpan sekaligus dalam
                satu transaksi.
            </p>
        </>
    );
}
