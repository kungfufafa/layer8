import type { Dispatch, SetStateAction } from 'react';

import { Choice, FormField } from '@/components/form-field';
import { recordTypeChoices, yesNoChoices } from '@/components/paths/choices';
import { ModeToggle, SkipNotice } from '@/components/paths/fields';
import { Input } from '@/components/ui/input';
import type { PathWizardState } from '@/lib/path-wizard';

interface Props {
    state: PathWizardState;
    setState: Dispatch<SetStateAction<PathWizardState>>;
    errors: Record<string, string>;
    skipNote: string;
    dnsRecordChoices: Record<string, string>;
    suggestedDnsTarget: string;
}

export function StepDns({ state, setState, errors, skipNote, dnsRecordChoices, suggestedDnsTarget }: Props) {
    return (
        <>
            <ModeToggle
                value={state.dns.mode}
                onChange={(mode) => setState((cur) => ({ ...cur, dns: { ...cur.dns, mode } }))}
            />

            {state.dns.mode === 'skip' && <SkipNotice message={skipNote} />}

            {state.dns.mode === 'existing' && (
                <FormField
                    id="dns_record_id"
                    label="Pilih DNS record *"
                    hint={
                        state.subdomain.mode === 'new' ? 'Subdomain baru biasanya memakai DNS record baru.' : undefined
                    }
                    error={errors['dns.dns_record_id']}
                >
                    <Choice
                        id="dns_record_id"
                        value={state.dns.dns_record_id ? String(state.dns.dns_record_id) : ''}
                        choices={dnsRecordChoices}
                        blank="Pilih DNS record"
                        onChange={(value) =>
                            setState((cur) => ({
                                ...cur,
                                dns: {
                                    ...cur.dns,
                                    dns_record_id: value ? Number(value) : null,
                                },
                            }))
                        }
                    />
                </FormField>
            )}

            {state.dns.mode === 'new' && (
                <>
                    <FormField id="dns_record_type" label="Jenis record *" error={errors['dns.record_type']}>
                        <Choice
                            id="dns_record_type"
                            value={state.dns.record_type}
                            choices={recordTypeChoices}
                            onChange={(value) =>
                                setState((cur) => ({
                                    ...cur,
                                    dns: { ...cur.dns, record_type: value || 'A' },
                                }))
                            }
                        />
                    </FormField>
                    <FormField
                        id="dns_target"
                        label="Target *"
                        hint={
                            state.dns.record_type === 'CNAME'
                                ? 'Nama domain tujuan, misalnya proxy.example.com.'
                                : 'Alamat IP tujuan. Boleh dikosongkan dulu jika IP akan diisi di langkah 3.'
                        }
                        error={errors['dns.target']}
                    >
                        <Input
                            id="dns_target"
                            autoCapitalize="none"
                            autoComplete="off"
                            spellCheck={false}
                            placeholder={state.dns.record_type === 'CNAME' ? 'target.example.com' : '198.51.100.10'}
                            value={suggestedDnsTarget}
                            aria-invalid={Boolean(errors['dns.target'])}
                            onChange={(event) =>
                                setState((cur) => ({
                                    ...cur,
                                    dns: {
                                        ...cur.dns,
                                        target: event.target.value,
                                        targetTouched: true,
                                    },
                                }))
                            }
                        />
                    </FormField>
                    <FormField id="dns_proxied" label="Lewat proxy Cloudflare" error={errors['dns.proxied']}>
                        <Choice
                            id="dns_proxied"
                            value={state.dns.proxied}
                            choices={yesNoChoices}
                            blank="Tidak diketahui"
                            onChange={(value) =>
                                setState((cur) => ({
                                    ...cur,
                                    dns: {
                                        ...cur.dns,
                                        proxied: value as '' | 'true' | 'false',
                                    },
                                }))
                            }
                        />
                    </FormField>
                    <p className="text-xs text-muted-foreground">
                        Record hanya dicatat di inventaris Layer8 dan tidak mengubah DNS di provider.
                    </p>
                </>
            )}
        </>
    );
}
