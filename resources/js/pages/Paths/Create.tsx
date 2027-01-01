import { router } from '@inertiajs/react';
import { IconArrowLeft, IconArrowRight, IconCheck, IconCopy, IconRoute } from '@tabler/icons-react';
import { Component, lazy, Suspense, type FormEvent, type ReactNode, useMemo, useState } from 'react';
import { toast } from 'sonner';

import { Page } from '@/components/page';
import { StepApp } from '@/components/paths/step-app';
import { StepDns } from '@/components/paths/step-dns';
import { StepHop } from '@/components/paths/step-hop';
import { StepIp } from '@/components/paths/step-ip';
import { StepNav } from '@/components/paths/step-nav';
import { StepServer } from '@/components/paths/step-server';
import { StepSubdomain } from '@/components/paths/step-subdomain';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter, CardHeader, CardTitle } from '@/components/ui/card';
import {
    buildPathPreview,
    createInitialState,
    type DuplicateDraft,
    effectiveDnsTarget,
    effectiveServiceName,
    errorsByStep,
    firstErrorStep,
    type PathWizardState,
    resolvedHostname,
    toPathPayload,
    WIZARD_STEPS,
    type WizardOptions,
    type WizardStepKey,
} from '@/lib/path-wizard';
import type { Kind } from '@/types/inventory';

const PathPreviewCard = lazy(() =>
    import('@/components/paths/path-preview').then((module) => ({ default: module.PathPreviewCard })),
);

class PreviewErrorBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
    state = { failed: false };

    static getDerivedStateFromError() {
        return { failed: true };
    }

    render() {
        return this.state.failed ? null : this.props.children;
    }
}

interface Props {
    options: WizardOptions;
    kinds: Kind[];
    duplicate: DuplicateDraft | null;
    requires_project: boolean;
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

                <StepNav stepIndex={stepIndex} preview={preview} errorStepSet={errorStepSet} onSelect={setStepIndex} />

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
                                    <StepSubdomain
                                        state={state}
                                        setState={setState}
                                        errors={errors}
                                        requiresProject={requires_project}
                                        skipNote={activeStep.skipNote}
                                    />
                                )}

                                {activeStep.key === 'dns' && (
                                    <StepDns
                                        state={state}
                                        setState={setState}
                                        errors={errors}
                                        skipNote={activeStep.skipNote}
                                        dnsRecordChoices={dnsRecordChoices}
                                        suggestedDnsTarget={suggestedDnsTarget}
                                    />
                                )}

                                {activeStep.key === 'ip' && (
                                    <StepIp
                                        state={state}
                                        setState={setState}
                                        errors={errors}
                                        skipNote={activeStep.skipNote}
                                        duplicate={duplicate}
                                    />
                                )}

                                {activeStep.key === 'hop' && (
                                    <StepHop
                                        state={state}
                                        setState={setState}
                                        errors={errors}
                                        skipNote={activeStep.skipNote}
                                        duplicate={duplicate}
                                        options={options}
                                    />
                                )}

                                {activeStep.key === 'server' && (
                                    <StepServer
                                        state={state}
                                        setState={setState}
                                        errors={errors}
                                        skipNote={activeStep.skipNote}
                                        duplicate={duplicate}
                                    />
                                )}

                                {activeStep.key === 'app' && (
                                    <StepApp
                                        state={state}
                                        setState={setState}
                                        errors={errors}
                                        skipNote={activeStep.skipNote}
                                        duplicate={duplicate}
                                        options={options}
                                        workloadChoices={workloadChoices}
                                        deploymentsForApp={deploymentsForApp}
                                        deploymentChoices={deploymentChoices}
                                        currentHost={currentHost}
                                        suggestedServiceName={suggestedServiceName}
                                    />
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

                    <PreviewErrorBoundary>
                        <Suspense fallback={null}>
                            <PathPreviewCard
                                preview={preview}
                                activeStep={activeStep.key}
                                errorSteps={errorStepSet}
                                onSelectStep={goToStep}
                            />
                        </Suspense>
                    </PreviewErrorBoundary>
                </div>
            </div>
        </Page>
    );
}
