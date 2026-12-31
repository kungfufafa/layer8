import { useForm } from '@inertiajs/react';
import { IconBrandLaravel, IconTemplate, type Icon as TablerIcon } from '@tabler/icons-react';
import { cn } from 'cn';
import { type SubmitEvent, useState } from 'react';

import { CardRow } from '@/components/card-row';
import { FormField } from '@/components/form-field';
import { DiscardChanges } from '@/components/inventory/discard-changes';
import { EntityIcon } from '@/components/inventory/entity-icon';
import { EntitySelect } from '@/components/inventory/entity-picker';
import { Page, Section, Sections } from '@/components/page';
import { SidePanel } from '@/components/side-panel';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { Input } from '@/components/ui/input';
import { useRole } from '@/hooks/use-role';
import { useUnsavedChanges } from '@/hooks/use-unsaved-changes';
import { entities } from '@/lib/entities';
import type { EntityType } from '@/types/inventory';

interface Template {
    id: number;
    name: string;
    description: string;
    definition: { creates?: string[]; framework_kind?: string };
}

const frameworkIcons: Record<string, TablerIcon> = { laravel: IconBrandLaravel };

/** What applying the template adds to the inventory. */
function Creates({ template }: { template: Template }) {
    const added: [EntityType, string][] = [
        ['app', entities.app.label],
        ['deployment', entities.deployment.label],
        ...(template.definition.creates ?? ['web']).map((role): [EntityType, string] => [
            'workload',
            `${entities.workload.label} ${role}`,
        ]),
    ];

    return (
        <span className="flex flex-wrap gap-1">
            {added.map(([type, label]) => {
                return (
                    <Badge key={label} variant="secondary">
                        <EntityIcon type={type} /> {label}
                    </Badge>
                );
            })}
        </span>
    );
}

const blank = {
    service_name: '',
    environment_id: null as number | null,
    location: '',
    project_id: null as number | null,
    compute_node_id: null as number | null,
    listener_id: null as number | null,
    listen_port: '',
};

type EntityField = 'environment_id' | 'project_id' | 'compute_node_id' | 'listener_id';

const entityFields: { name: EntityField; label: string; type: EntityType; hint?: string }[] = [
    { name: 'environment_id', label: 'Environment *', type: 'environment' },
    { name: 'project_id', label: 'Project', type: 'project' },
    { name: 'compute_node_id', label: 'Server', type: 'compute_node' },
    {
        name: 'listener_id',
        label: 'Listener',
        type: 'hop_listener',
        hint: 'Kalau diisi, aturan ke aplikasi ini langsung dibuat di listener itu.',
    },
];

function ApplyTemplate({
    template,
    onClose,
    onApplied,
    onHasChanges,
}: {
    template: Template;
    onClose: () => void;
    onApplied: () => void;
    onHasChanges: (hasChanges: boolean) => void;
}) {
    const { data, setData, errors, processing, transform, post } = useForm(blank);

    const change = <K extends keyof typeof blank>(name: K, value: (typeof blank)[K]) => {
        onHasChanges(true);
        setData((current) => ({ ...current, [name]: value }));
    };

    const apply = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();

        transform(
            (current) =>
                ({
                    ...current,
                    location: current.location || null,
                    listen_port: current.listen_port ? Number(current.listen_port) : null,
                }) as never,
        );
        post(`/templates/${template.id}/applications`, { preserveScroll: true, onSuccess: onApplied });
    };

    return (
        <SidePanel
            label={`Pakai ${template.name}`}
            onClose={onClose}
            header={<h2 className="truncate text-sm font-medium">Pakai {template.name}</h2>}
        >
            <form noValidate onSubmit={apply} className="flex min-h-0 flex-1 flex-col">
                <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-3">
                    <div className="flex flex-col gap-1.5">
                        <p className="text-xs font-semibold text-foreground-light">Yang dibuat</p>
                        <Creates template={template} />
                    </div>
                    <FormField
                        id="service_name"
                        label="Nama layanan *"
                        hint="Pakai nama subdomain-nya, supaya jalurnya langsung terhubung."
                        error={errors.service_name}
                    >
                        <Input
                            id="service_name"
                            autoFocus
                            autoCapitalize="none"
                            autoComplete="off"
                            spellCheck={false}
                            placeholder="app.example.com"
                            value={data.service_name}
                            aria-invalid={Boolean(errors.service_name)}
                            onChange={(event) => change('service_name', event.target.value)}
                        />
                    </FormField>
                    {entityFields.map(({ name, label, type, hint }) => (
                        <FormField key={name} id={name} label={label} hint={hint} error={errors[name]}>
                            <EntitySelect
                                id={name}
                                type={type}
                                value={data[name]}
                                isInvalid={Boolean(errors[name])}
                                onChange={(value) => change(name, value)}
                            />
                        </FormField>
                    ))}
                    <FormField id="listen_port" label="Port" error={errors.listen_port}>
                        <Input
                            id="listen_port"
                            inputMode="numeric"
                            autoComplete="off"
                            placeholder="8080"
                            value={data.listen_port}
                            aria-invalid={Boolean(errors.listen_port)}
                            onChange={(event) => change('listen_port', event.target.value.replace(/\D/g, ''))}
                        />
                    </FormField>
                    <FormField
                        id="location"
                        label="Lokasi"
                        hint="Isi kalau aplikasi ini dipasang lebih dari sekali di environment yang sama."
                        error={errors.location}
                    >
                        <Input
                            id="location"
                            autoComplete="off"
                            value={data.location}
                            aria-invalid={Boolean(errors.location)}
                            onChange={(event) => change('location', event.target.value)}
                        />
                    </FormField>
                </div>
                <div className="flex shrink-0 justify-end gap-2 border-t border-border-light bg-background-secondary p-2">
                    <Button variant="outline" size="sm" onClick={onClose}>
                        Batal
                    </Button>
                    <Button type="submit" size="sm" disabled={processing}>
                        Buat
                    </Button>
                </div>
            </form>
        </SidePanel>
    );
}

export default function Index({ templates }: { templates: Template[] }) {
    const [chosen, setChosen] = useState<Template | null>(null);
    const { guard, setHasChanges, isAsking, discard, keepEditing } = useUnsavedChanges();
    const { canEdit } = useRole();

    const choose = (template: Template | null) => {
        setHasChanges(false);
        setChosen(template);
    };
    const close = () => choose(null);

    return (
        <Page
            icon={IconTemplate}
            title="Template"
            onClosePanel={chosen ? () => guard(close) : undefined}
            panel={
                chosen && (
                    <ApplyTemplate
                        key={chosen.id}
                        template={chosen}
                        onClose={() => guard(close)}
                        onApplied={close}
                        onHasChanges={setHasChanges}
                    />
                )
            }
        >
            <Sections>
                <Section
                    title="Template"
                    description="Isi satu formulir, lalu aplikasi beserta deployment dan workload-nya langsung dibuat."
                >
                    <Card>
                        <CardContent className="p-0">
                            {templates.length === 0 && (
                                <p className="px-3 py-2.5 text-muted-foreground">Belum ada template.</p>
                            )}
                            <ul className="divide-y">
                                {templates.map((template) => (
                                    <li
                                        key={template.id}
                                        className={cn(
                                            'flex items-start gap-3 px-3 py-3',
                                            template.id === chosen?.id && 'bg-primary-subtle',
                                        )}
                                    >
                                        <CardRow
                                            icon={
                                                frameworkIcons[template.definition.framework_kind ?? ''] ??
                                                entities.app.icon
                                            }
                                            title={template.name}
                                            description={
                                                <>
                                                    <p className="mb-2">{template.description}</p>
                                                    <Creates template={template} />
                                                </>
                                            }
                                        >
                                            {canEdit && (
                                                <Button
                                                    variant="outline"
                                                    size="sm"
                                                    aria-label={`Pakai ${template.name}`}
                                                    onClick={() => guard(() => choose(template))}
                                                >
                                                    Pakai
                                                </Button>
                                            )}
                                        </CardRow>
                                    </li>
                                ))}
                            </ul>
                        </CardContent>
                    </Card>
                </Section>
            </Sections>
            <DiscardChanges isOpen={isAsking} onDiscard={discard} onKeep={keepEditing} />
        </Page>
    );
}
