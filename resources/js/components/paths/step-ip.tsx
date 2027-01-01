import type { Dispatch, SetStateAction } from 'react';

import { Choice, FormField } from '@/components/form-field';
import { EntitySelect } from '@/components/inventory/entity-picker';
import { exposureChoices } from '@/components/paths/choices';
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

export function StepIp({ state, setState, errors, skipNote, duplicate }: Props) {
    return (
        <>
            <ModeToggle
                value={state.ip.mode}
                newLabel={duplicate ? 'Buat IP baru' : 'Buat baru'}
                onChange={(mode) => setState((cur) => ({ ...cur, ip: { ...cur.ip, mode } }))}
            />

            {state.ip.mode === 'skip' && <SkipNotice message={skipNote} />}

            {state.ip.mode === 'existing' && (
                <FormField id="ip_id" label="Pilih alamat IP *" error={errors['ip.ip_id']}>
                    <EntitySelect
                        id="ip_id"
                        type="ip"
                        value={state.ip.ip_id}
                        isInvalid={Boolean(errors['ip.ip_id'])}
                        onChange={(value) => setState((cur) => ({ ...cur, ip: { ...cur.ip, ip_id: value } }))}
                    />
                </FormField>
            )}

            {state.ip.mode === 'new' && (
                <>
                    <FormField id="ip_address" label="Alamat IP *" error={errors['ip.address']}>
                        <Input
                            id="ip_address"
                            autoCapitalize="none"
                            autoComplete="off"
                            spellCheck={false}
                            placeholder="198.51.100.10"
                            value={state.ip.address}
                            aria-invalid={Boolean(errors['ip.address'])}
                            onChange={(event) =>
                                setState((cur) => ({
                                    ...cur,
                                    ip: { ...cur.ip, address: event.target.value },
                                }))
                            }
                        />
                    </FormField>
                    <FormField id="ip_network_id" label="Network" error={errors['ip.network_id']}>
                        <EntitySelect
                            id="ip_network_id"
                            type="network"
                            value={state.ip.network_id}
                            isInvalid={Boolean(errors['ip.network_id'])}
                            onChange={(value) =>
                                setState((cur) => ({
                                    ...cur,
                                    ip: { ...cur.ip, network_id: value },
                                }))
                            }
                        />
                    </FormField>
                    <FormField id="ip_exposure" label="Bisa diakses dari" error={errors['ip.exposure']}>
                        <Choice
                            id="ip_exposure"
                            value={state.ip.exposure}
                            choices={exposureChoices}
                            blank="Belum diketahui"
                            onChange={(value) =>
                                setState((cur) => ({
                                    ...cur,
                                    ip: { ...cur.ip, exposure: value },
                                }))
                            }
                        />
                    </FormField>
                </>
            )}
        </>
    );
}
