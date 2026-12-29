import { router } from '@inertiajs/react';
import {
    IconAlertTriangle,
    IconArrowLeft,
    IconArrowRight,
    IconCheck,
    IconCopy,
    IconPlus,
    IconRoute,
    IconTrash,
} from '@tabler/icons-react';
import { cn } from 'cn';
import { type FormEvent, useMemo, useState } from 'react';
import { toast } from 'sonner';

import { Choice, FormField } from '@/components/form-field';
import { useKinds } from '@/components/inventory/attributes';
import { EntitySelect } from '@/components/inventory/entity-picker';
import { Page } from '@/components/page';
import { PathPreviewCard } from '@/components/paths/path-preview';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter, CardHeader, CardTitle } from '@/components/ui/card';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import { lifecycles } from '@/lib/inventory';
import {
    blankHopEntry,
    buildPathPreview,
    createInitialState,
    type DuplicateDraft,
    effectiveDnsTarget,
    effectiveServiceName,
    errorsByStep,
    firstErrorStep,
    type HopEntryState,
    type PathWizardState,
    resolvedHostname,
    type StepMode,
    toPathPayload,
    WIZARD_STEPS,
    type WizardOptions,
    type WizardStepKey,
} from '@/lib/path-wizard';
import type { Kind, Lifecycle } from '@/types/inventory';

interface Props {
    options: WizardOptions;
    kinds: Kind[];
    duplicate: DuplicateDraft | null;
    requires_project: boolean;
}

const recordTypeChoices = { A: 'A (IPv4)', AAAA: 'AAAA (IPv6)', CNAME: 'CNAME (Alias)' };
const yesNoChoices = { true: 'Ya', false: 'Tidak' };
const exposureChoices = { public: 'Publik', internal: 'Internal', partner: 'Partner' };
const hopCategoryChoices = { proxy: 'Proxy', forwarding: 'Penerus (NAT, firewall)' };
const tlsModeChoices = {
    terminate: 'Dibuka di sini (terminate)',
    passthrough: 'Diteruskan apa adanya (passthrough)',
    reencrypt: 'Dibuka lalu dienkripsi lagi (reencrypt)',
};
const protocolChoices = { tcp: 'TCP', udp: 'UDP' };
const computeCategoryChoices = { host: 'Server', cluster: 'Cluster', managed_platform: 'Platform terkelola' };
const hostTypeChoices = {
    vps: 'VPS',
    vm: 'VM',
    bare_metal: 'Server fisik',
    cloud_instance: 'Instance cloud',
    container_host: 'Host container',
};
const ownershipChoices = { self_owned: 'Milik sendiri', paid: 'Sewa' };
const roleChoices = { web: 'Web', worker: 'Worker', scheduler: 'Scheduler' };
const tierChoices = {
    '1': 'Tier 1 (paling penting)',
    '2': 'Tier 2',
    '3': 'Tier 3',
    '4': 'Tier 4',
    '5': 'Tier 5',
};
const lifecycleChoices = Object.fromEntries(
    Object.entries(lifecycles).map(([key, value]) => [key, value.label]),
) as Record<Lifecycle, string>;

function KindChoice({ category, ...props }: { category: string } & Omit<Parameters<typeof Choice>[0], 'choices'>) {
    const kinds = useKinds(category);
    return <Choice choices={Object.fromEntries(kinds.map(({ kind, label }) => [kind, label]))} {...props} />;
}

function ModeToggle({
    value,
    onChange,
    newLabel = 'Buat baru',
    existingLabel = 'Pakai yang ada',
}: {
    value: StepMode;
    onChange: (mode: StepMode) => void;
    newLabel?: string;
    existingLabel?: string;
}) {
    const modes: { key: StepMode; label: string }[] = [
        { key: 'new', label: newLabel },
        { key: 'existing', label: existingLabel },
        { key: 'skip', label: 'Lewati' },
    ];

    return (
        <div role="radiogroup" className="flex flex-wrap gap-1.5">
            {modes.map((mode) => (
                <Button
                    key={mode.key}
                    type="button"
                    size="sm"
                    variant={value === mode.key ? 'default' : 'outline'}
                    aria-pressed={value === mode.key}
                    onClick={() => onChange(mode.key)}
                >
                    {mode.label}
                </Button>
            ))}
        </div>
    );
}

function SkipNotice({ message }: { message: string }) {
    return (
        <div className="flex items-start gap-2 rounded-lg border border-border-light bg-background-secondary p-3 text-xs text-muted-foreground">
            <IconAlertTriangle className="mt-0.5 size-4 shrink-0 text-tag-orange-foreground" />
            <p>{message}</p>
        </div>
    );
}

export default function Create({ options, duplicate, requires_project }: Props) {
    const [stepIndex, setStepIndex] = useState(0);
    const [state, setState] = useState<PathWizardState>(() => createInitialState(options, duplicate, requires_project));
    const [errors, setErrors] = useState<Record<string, string>>({});
    const [processing, setProcessing] = useState(false);

    const activeStep = WIZARD_STEPS[stepIndex];
    const preview = useMemo(() => buildPathPreview(state, options), [state, options]);
    const groupedErrors = useMemo(() => errorsByStep(errors), [errors]);
    const errorStepSet = useMemo(
        () =>
            new Set<WizardStepKey>(
                WIZARD_STEPS.filter((step) => Object.keys(groupedErrors[step.key]).length > 0).map((step) => step.key),
            ),
        [groupedErrors],
    );

    const goToStep = (key: WizardStepKey) => {
        const index = WIZARD_STEPS.findIndex((step) => step.key === key);
        if (index >= 0) {
            setStepIndex(index);
        }
    };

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

    const submit = (event: FormEvent) => {
        event.preventDefault();
        if (stepIndex < WIZARD_STEPS.length - 1) {
            setStepIndex((current) => Math.min(current + 1, WIZARD_STEPS.length - 1));
            return;
        }

        router.post('/paths', toPathPayload(state, options) as never, {
            preserveScroll: true,
            onStart: () => setProcessing(true),
            onFinish: () => setProcessing(false),
            onError: (serverErrors) => {
                setErrors(serverErrors);
                const target = firstErrorStep(serverErrors);
                if (target) {
                    goToStep(target);
                }
                const firstMessage = Object.values(serverErrors)[0];
                if (firstMessage) {
                    toast.error(firstMessage);
                }
            },
        });
    };

    const dnsRecordsForSubdomain = useMemo(() => {
        if (state.subdomain.mode === 'existing' && state.subdomain.subdomain_id) {
            return options.dns_records.filter((record) => record.subdomain_id === state.subdomain.subdomain_id);
        }
        return options.dns_records;
    }, [options.dns_records, state.subdomain.mode, state.subdomain.subdomain_id]);

    const dnsRecordChoices = useMemo(
        () =>
            Object.fromEntries(
                dnsRecordsForSubdomain.map((record) => {
                    const sub = options.subdomains.find((item) => item.id === record.subdomain_id);
                    const prefix = sub ? `${sub.hostname} · ` : '';
                    return [String(record.id), `${prefix}${record.record_type} → ${record.target}`];
                }),
            ),
        [dnsRecordsForSubdomain, options.subdomains],
    );

    const workloadChoices = useMemo(
        () =>
            Object.fromEntries(
                options.workloads.map((workload) => [
                    String(workload.id),
                    `${workload.label}${workload.listen_port ? ` (:${workload.listen_port})` : ''}`,
                ]),
            ),
        [options.workloads],
    );

    const deploymentsForApp = useMemo(
        () => options.deployments.filter((deployment) => deployment.app_id === state.app.app_id),
        [options.deployments, state.app.app_id],
    );

    const deploymentChoices = useMemo(
        () =>
            Object.fromEntries(
                deploymentsForApp.map((deployment) => {
                    const env = options.environments.find((item) => item.id === deployment.environment_id);
                    const suffix = deployment.location ? ` (${deployment.location})` : '';
                    return [String(deployment.id), `${env?.name ?? `Env #${deployment.environment_id}`}${suffix}`];
                }),
            ),
        [deploymentsForApp, options.environments],
    );

    const stepErrorBanner = errors.path ?? (activeStep.key === 'hop' ? errors.hop : undefined);
    const currentHost = resolvedHostname(state, options);
    const suggestedDnsTarget = effectiveDnsTarget(state, options);
    const suggestedServiceName = effectiveServiceName(state, options);

    return (
        <Page icon={IconRoute} title={duplicate ? 'Duplikat jalur' : 'Tambah jalur'}>
            <div className="mx-auto flex w-full max-w-5xl flex-col gap-4 p-4">
                {duplicate && (
                    <div className="flex items-start gap-2.5 rounded-lg border border-border-light bg-background-secondary px-3.5 py-2.5 text-xs text-muted-foreground">
                        <IconCopy className="mt-0.5 size-4 shrink-0 text-primary" />
                        <p>
                            Diisi dari jalur{' '}
                            <span className="font-medium text-foreground">{duplicate.source_hostname}</span>.
                            Infrastruktur bersama (IP, hop, server) tetap memakai item yang sama secara default. Login
                            SSH, monitor, jadwal backup, dan data hasil sinkronisasi tidak ikut disalin.
                        </p>
                    </div>
                )}

                <nav aria-label="Langkah tambah jalur" className="flex flex-wrap gap-1.5">
                    {WIZARD_STEPS.map((step, index) => {
                        const isActive = index === stepIndex;
                        const hasError = errorStepSet.has(step.key);
                        const node = preview.nodes.find((item) => item.step === step.key);
                        const isFilled = node?.status === 'existing' || node?.status === 'new';
                        const isSkipped = node?.status === 'skipped';

                        return (
                            <button
                                key={step.key}
                                type="button"
                                aria-current={isActive ? 'step' : undefined}
                                onClick={() => setStepIndex(index)}
                                className={cn(
                                    'flex cursor-pointer items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs transition-colors',
                                    isActive
                                        ? 'border-primary bg-primary-subtle font-medium text-foreground'
                                        : hasError
                                          ? 'border-destructive bg-background text-destructive hover:bg-accent'
                                          : 'border-border-light bg-background text-muted-foreground hover:bg-accent hover:text-foreground',
                                )}
                            >
                                <span
                                    className={cn(
                                        'flex size-4 shrink-0 items-center justify-center rounded-full text-2xs font-semibold',
                                        hasError
                                            ? 'bg-destructive text-destructive-foreground'
                                            : isActive
                                              ? 'bg-primary text-primary-foreground'
                                              : isFilled
                                                ? 'bg-tag-green text-tag-green-foreground'
                                                : isSkipped
                                                  ? 'bg-tag-orange text-tag-orange-foreground'
                                                  : 'bg-muted text-muted-foreground',
                                    )}
                                >
                                    {hasError ? (
                                        '!'
                                    ) : isFilled && !isActive ? (
                                        <IconCheck className="size-3" />
                                    ) : (
                                        step.number
                                    )}
                                </span>
                                <span>{step.shortTitle}</span>
                            </button>
                        );
                    })}
                </nav>

                <div className="grid grid-cols-1 items-start gap-4 lg:grid-cols-[minmax(0,1fr)_22rem]">
                    <form noValidate onSubmit={submit}>
                        <Card>
                            <CardHeader className="border-b border-border-light pb-3">
                                <div className="flex items-center justify-between gap-2">
                                    <CardTitle className="text-sm font-medium">
                                        Langkah {activeStep.number} dari {WIZARD_STEPS.length}: {activeStep.title}
                                    </CardTitle>
                                    {activeStep.key === 'app' && <Badge variant="secondary">Langkah terakhir</Badge>}
                                </div>
                                <p className="text-xs text-muted-foreground">{activeStep.description}</p>
                            </CardHeader>

                            <CardContent className="flex flex-col gap-4 pt-4">
                                {stepErrorBanner && (
                                    <p className="rounded-md border border-destructive/40 bg-tag-red/30 px-3 py-2 text-xs text-destructive">
                                        {stepErrorBanner}
                                    </p>
                                )}

                                {activeStep.key === 'subdomain' && (
                                    <>
                                        <FormField
                                            id="project_id"
                                            label={requires_project ? 'Project *' : 'Project'}
                                            hint={
                                                requires_project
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
                                            onChange={(mode) =>
                                                setState((cur) => ({ ...cur, subdomain: { ...cur.subdomain, mode } }))
                                            }
                                        />

                                        {state.subdomain.mode === 'skip' && (
                                            <SkipNotice message={activeStep.skipNote} />
                                        )}

                                        {state.subdomain.mode === 'existing' && (
                                            <FormField
                                                id="subdomain_id"
                                                label="Pilih subdomain *"
                                                error={errors['subdomain.subdomain_id']}
                                            >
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
                                                <FormField
                                                    id="subdomain_lifecycle"
                                                    label="Status"
                                                    error={errors['subdomain.details.lifecycle']}
                                                >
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
                                                    error={
                                                        errors['subdomain.notes'] ?? errors['subdomain.details.notes']
                                                    }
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
                                )}

                                {activeStep.key === 'dns' && (
                                    <>
                                        <ModeToggle
                                            value={state.dns.mode}
                                            onChange={(mode) =>
                                                setState((cur) => ({ ...cur, dns: { ...cur.dns, mode } }))
                                            }
                                        />

                                        {state.dns.mode === 'skip' && <SkipNotice message={activeStep.skipNote} />}

                                        {state.dns.mode === 'existing' && (
                                            <FormField
                                                id="dns_record_id"
                                                label="Pilih DNS record *"
                                                hint={
                                                    state.subdomain.mode === 'new'
                                                        ? 'Subdomain baru biasanya memakai DNS record baru.'
                                                        : undefined
                                                }
                                                error={errors['dns.dns_record_id']}
                                            >
                                                <Choice
                                                    id="dns_record_id"
                                                    value={
                                                        state.dns.dns_record_id ? String(state.dns.dns_record_id) : ''
                                                    }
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
                                                <FormField
                                                    id="dns_record_type"
                                                    label="Jenis record *"
                                                    error={errors['dns.record_type']}
                                                >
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
                                                        placeholder={
                                                            state.dns.record_type === 'CNAME'
                                                                ? 'target.example.com'
                                                                : '198.51.100.10'
                                                        }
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
                                                <FormField
                                                    id="dns_proxied"
                                                    label="Lewat proxy Cloudflare"
                                                    error={errors['dns.proxied']}
                                                >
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
                                                    Record hanya dicatat di inventaris Layer8 dan tidak mengubah DNS di
                                                    provider.
                                                </p>
                                            </>
                                        )}
                                    </>
                                )}

                                {activeStep.key === 'ip' && (
                                    <>
                                        <ModeToggle
                                            value={state.ip.mode}
                                            newLabel={duplicate ? 'Buat IP baru' : 'Buat baru'}
                                            onChange={(mode) =>
                                                setState((cur) => ({ ...cur, ip: { ...cur.ip, mode } }))
                                            }
                                        />

                                        {state.ip.mode === 'skip' && <SkipNotice message={activeStep.skipNote} />}

                                        {state.ip.mode === 'existing' && (
                                            <FormField id="ip_id" label="Pilih alamat IP *" error={errors['ip.ip_id']}>
                                                <EntitySelect
                                                    id="ip_id"
                                                    type="ip"
                                                    value={state.ip.ip_id}
                                                    isInvalid={Boolean(errors['ip.ip_id'])}
                                                    onChange={(value) =>
                                                        setState((cur) => ({ ...cur, ip: { ...cur.ip, ip_id: value } }))
                                                    }
                                                />
                                            </FormField>
                                        )}

                                        {state.ip.mode === 'new' && (
                                            <>
                                                <FormField
                                                    id="ip_address"
                                                    label="Alamat IP *"
                                                    error={errors['ip.address']}
                                                >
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
                                                <FormField
                                                    id="ip_network_id"
                                                    label="Network"
                                                    error={errors['ip.network_id']}
                                                >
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
                                                <FormField
                                                    id="ip_exposure"
                                                    label="Bisa diakses dari"
                                                    error={errors['ip.exposure']}
                                                >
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
                                )}

                                {activeStep.key === 'hop' && (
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
                                                            ? cur.hop.hops.map((entry, idx) =>
                                                                  idx === 0 ? { ...entry, mode } : entry,
                                                              )
                                                            : [{ ...blankHopEntry(), mode }];
                                                    return { ...cur, hop: { mode, hops } };
                                                })
                                            }
                                        />

                                        {state.hop.mode === 'skip' && <SkipNotice message={activeStep.skipNote} />}

                                        {state.hop.mode !== 'skip' && (
                                            <div className="flex flex-col gap-4">
                                                {state.hop.hops.map((entry, index) => {
                                                    const prefix = `hop.hops.${index}`;
                                                    const hopListeners = entry.hop_id
                                                        ? options.listeners.filter((l) => l.hop_id === entry.hop_id)
                                                        : [];
                                                    const listenerChoices = Object.fromEntries(
                                                        hopListeners.map((listener) => {
                                                            const ip = options.ips.find((i) => i.id === listener.ip_id);
                                                            const addr = ip ? `${ip.address}` : 'Semua IP';
                                                            const port = listener.port ? `:${listener.port}` : '';
                                                            return [
                                                                String(listener.id),
                                                                `${addr}${port} (${listener.protocol.toUpperCase()})`,
                                                            ];
                                                        }),
                                                    );

                                                    return (
                                                        <div
                                                            key={index}
                                                            className="flex flex-col gap-3 rounded-lg border border-border-light bg-background-secondary/40 p-3"
                                                        >
                                                            {state.hop.hops.length > 1 && (
                                                                <div className="flex flex-wrap items-center justify-between gap-2">
                                                                    <span className="text-xs font-medium">
                                                                        Hop {index + 1}
                                                                    </span>
                                                                    <div className="flex items-center gap-1.5">
                                                                        <Button
                                                                            type="button"
                                                                            size="sm"
                                                                            variant={
                                                                                entry.mode === 'existing'
                                                                                    ? 'default'
                                                                                    : 'outline'
                                                                            }
                                                                            onClick={() =>
                                                                                updateHop(index, { mode: 'existing' })
                                                                            }
                                                                        >
                                                                            Pakai yang ada
                                                                        </Button>
                                                                        <Button
                                                                            type="button"
                                                                            size="sm"
                                                                            variant={
                                                                                entry.mode === 'new'
                                                                                    ? 'default'
                                                                                    : 'outline'
                                                                            }
                                                                            onClick={() =>
                                                                                updateHop(index, { mode: 'new' })
                                                                            }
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
                                                                                        hops: cur.hop.hops.filter(
                                                                                            (_, idx) => idx !== index,
                                                                                        ),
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
                                                                            isInvalid={Boolean(
                                                                                errors[`${prefix}.hop_id`],
                                                                            )}
                                                                            onChange={(value) =>
                                                                                pickExistingHop(index, value)
                                                                            }
                                                                        />
                                                                    </FormField>

                                                                    {entry.hop_id && hopListeners.length > 0 && (
                                                                        <label className="flex cursor-pointer items-center gap-2 text-xs">
                                                                            <Checkbox
                                                                                checked={entry.create_listener}
                                                                                onCheckedChange={(checked) =>
                                                                                    updateHop(index, {
                                                                                        create_listener:
                                                                                            Boolean(checked),
                                                                                    })
                                                                                }
                                                                            />
                                                                            Buat listener baru di hop ini
                                                                        </label>
                                                                    )}

                                                                    {entry.hop_id &&
                                                                    !entry.create_listener &&
                                                                    hopListeners.length > 0 ? (
                                                                        <FormField
                                                                            id={`hop_${index}_listener_id`}
                                                                            label="Listener *"
                                                                            error={errors[`${prefix}.listener_id`]}
                                                                        >
                                                                            <Choice
                                                                                id={`hop_${index}_listener_id`}
                                                                                value={
                                                                                    entry.listener_id
                                                                                        ? String(entry.listener_id)
                                                                                        : ''
                                                                                }
                                                                                choices={listenerChoices}
                                                                                onChange={(value) =>
                                                                                    updateHop(index, {
                                                                                        listener_id: value
                                                                                            ? Number(value)
                                                                                            : null,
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
                                                                                                port: event.target.value.replace(
                                                                                                    /\D/g,
                                                                                                    '',
                                                                                                ),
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
                                                                                                protocol:
                                                                                                    value || 'tcp',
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
                                                                            aria-invalid={Boolean(
                                                                                errors[`${prefix}.name`],
                                                                            )}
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
                                                                                onChange={(value) =>
                                                                                    updateHop(index, { kind: value })
                                                                                }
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
                                                                                        port: event.target.value.replace(
                                                                                            /\D/g,
                                                                                            '',
                                                                                        ),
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
                                                                        aria-invalid={Boolean(
                                                                            errors[`${prefix}.match_path`],
                                                                        )}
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
                                                                        aria-invalid={Boolean(
                                                                            errors[`${prefix}.target_port`],
                                                                        )}
                                                                        onChange={(event) =>
                                                                            updateHop(index, {
                                                                                target_port: event.target.value.replace(
                                                                                    /\D/g,
                                                                                    '',
                                                                                ),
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
                                )}

                                {activeStep.key === 'server' && (
                                    <>
                                        <ModeToggle
                                            value={state.server.mode}
                                            newLabel={duplicate ? 'Buat server baru' : 'Buat baru'}
                                            onChange={(mode) =>
                                                setState((cur) => ({ ...cur, server: { ...cur.server, mode } }))
                                            }
                                        />

                                        {state.server.mode === 'skip' && <SkipNotice message={activeStep.skipNote} />}

                                        {state.server.mode === 'existing' && (
                                            <FormField
                                                id="compute_node_id"
                                                label="Pilih server *"
                                                error={errors['server.compute_node_id']}
                                            >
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
                                                <FormField
                                                    id="server_name"
                                                    label="Nama server *"
                                                    error={errors['server.name']}
                                                >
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
                                                    <FormField
                                                        id="server_category"
                                                        label="Kategori *"
                                                        error={errors['server.category']}
                                                    >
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
                                                    <FormField
                                                        id="server_host_type"
                                                        label="Jenis host"
                                                        error={errors['server.host_type']}
                                                    >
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
                                                    <FormField
                                                        id="server_ownership"
                                                        label="Kepemilikan"
                                                        error={errors['server.ownership']}
                                                    >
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
                                                    <FormField
                                                        id="server_site"
                                                        label="Lokasi sendiri"
                                                        error={errors['server.site']}
                                                    >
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
                                                    <FormField
                                                        id="server_location"
                                                        label="Region provider"
                                                        error={errors['server.location']}
                                                    >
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
                                                <FormField
                                                    id="server_provider_id"
                                                    label="Provider"
                                                    error={errors['server.provider_id']}
                                                >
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
                                )}

                                {activeStep.key === 'app' && (
                                    <>
                                        <ModeToggle
                                            value={state.app.mode}
                                            newLabel={duplicate ? 'Buat salinan aplikasi' : 'Buat baru'}
                                            existingLabel="Pakai workload yang ada"
                                            onChange={(mode) =>
                                                setState((cur) => ({ ...cur, app: { ...cur.app, mode } }))
                                            }
                                        />

                                        {state.app.mode === 'skip' && <SkipNotice message={activeStep.skipNote} />}

                                        {state.app.mode === 'existing' && (
                                            <FormField
                                                id="workload_id"
                                                label="Pilih workload *"
                                                error={errors['app.workload_id']}
                                            >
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
                                                        <FormField
                                                            id="app_id"
                                                            label="Pilih aplikasi *"
                                                            error={errors['app.app_id']}
                                                        >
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
                                                                    value={
                                                                        state.app.deployment_id
                                                                            ? String(state.app.deployment_id)
                                                                            : ''
                                                                    }
                                                                    choices={deploymentChoices}
                                                                    blank="Buat deployment baru"
                                                                    onChange={(value) =>
                                                                        setState((cur) => ({
                                                                            ...cur,
                                                                            app: {
                                                                                ...cur.app,
                                                                                deployment_id: value
                                                                                    ? Number(value)
                                                                                    : null,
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
                                                            <FormField
                                                                id="app_tier"
                                                                label="Tier"
                                                                error={errors['app.tier']}
                                                            >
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
                                                                isInvalid={Boolean(
                                                                    errors['app.environment_id'] ||
                                                                    errors['app.app_id'],
                                                                )}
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
                                                    <FormField
                                                        id="app_role"
                                                        label="Peran workload *"
                                                        error={errors['app.role']}
                                                    >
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
                                                    <FormField
                                                        id="app_runtime_kind"
                                                        label="Runtime"
                                                        error={errors['app.runtime_kind']}
                                                    >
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
                                                    <FormField
                                                        id="app_listen_port"
                                                        label="Port"
                                                        error={errors['app.listen_port']}
                                                    >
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
                                                                        listen_port: event.target.value.replace(
                                                                            /\D/g,
                                                                            '',
                                                                        ),
                                                                    },
                                                                }))
                                                            }
                                                        />
                                                    </FormField>
                                                </div>
                                            </>
                                        )}

                                        <p className="text-xs text-muted-foreground">
                                            Belum ada yang disimpan sampai Anda menekan Simpan jalur. Semua langkah akan
                                            disimpan sekaligus dalam satu transaksi.
                                        </p>
                                    </>
                                )}
                            </CardContent>

                            <CardFooter className="flex flex-wrap items-center justify-between gap-2 border-t border-border-light bg-background-secondary/50 px-4 py-3">
                                <Button
                                    type="button"
                                    variant="outline"
                                    size="sm"
                                    disabled={stepIndex === 0 || processing}
                                    onClick={() => setStepIndex((current) => Math.max(0, current - 1))}
                                >
                                    <IconArrowLeft /> Sebelumnya
                                </Button>

                                <div className="flex flex-wrap items-center gap-2">
                                    {stepIndex < WIZARD_STEPS.length - 1 ? (
                                        <Button type="submit" size="sm">
                                            Lanjut <IconArrowRight />
                                        </Button>
                                    ) : (
                                        <Button type="submit" size="sm" disabled={processing}>
                                            <IconCheck /> {processing ? 'Menyimpan...' : 'Simpan jalur'}
                                        </Button>
                                    )}
                                </div>
                            </CardFooter>
                        </Card>
                    </form>

                    <PathPreviewCard
                        preview={preview}
                        activeStep={activeStep.key}
                        errorSteps={errorStepSet}
                        onSelectStep={goToStep}
                    />
                </div>
            </div>
        </Page>
    );
}
