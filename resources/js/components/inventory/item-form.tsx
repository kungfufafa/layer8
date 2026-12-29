import { useForm } from '@inertiajs/react';
import { IconPlus, IconX } from '@tabler/icons-react';
import { type ReactNode, type SubmitEvent, useEffect, useRef, useState } from 'react';

import { Choice, FormField } from '@/components/form-field';
import { useKinds } from '@/components/inventory/attributes';
import { EntityChip } from '@/components/inventory/entity-chip';
import { EntitySelect, PickerPopover } from '@/components/inventory/entity-picker';
import { SidePanel } from '@/components/side-panel';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import { useDnsHost } from '@/hooks/use-dns-host';
import { useRole } from '@/hooks/use-role';
import { entities, type Field, type LinkField } from '@/lib/entities';
import { formatMoney, keyOf, lifecycleKeys, lifecycles } from '@/lib/inventory';
import {
    editableItem,
    type FormValue,
    isBlank,
    isShown,
    linkTo,
    markOf,
    prefilledItem,
    textOf,
    toPayload,
} from '@/lib/items';
import type { EntityKey, EntityType, Item, Lifecycle, LinkTarget } from '@/types/inventory';

const unknown = 'Belum diketahui';

function Section({ title, children }: { title: string; children: ReactNode }) {
    return (
        <fieldset className="flex min-w-0 flex-col gap-4">
            <legend className="mb-3 text-sm font-medium">{title}</legend>
            {children}
        </fieldset>
    );
}

function KindChoice({ category, ...props }: { category: string } & Omit<Parameters<typeof Choice>[0], 'choices'>) {
    const kinds = useKinds(category);

    return <Choice choices={Object.fromEntries(kinds.map(({ kind, label }) => [kind, label]))} {...props} />;
}

function KindChecklist({
    category,
    value,
    onChange,
}: {
    category: string;
    value: string[];
    onChange: (value: string[]) => void;
}) {
    return (
        <div className="grid grid-cols-2 gap-2">
            {useKinds(category).map(({ kind, label }) => (
                <label key={kind} className="flex cursor-pointer items-center gap-2">
                    <Checkbox
                        checked={value.includes(kind)}
                        onCheckedChange={(checked) =>
                            onChange(checked ? [...value, kind] : value.filter((other) => other !== kind))
                        }
                    />
                    {label}
                </label>
            ))}
        </div>
    );
}

function TargetList({
    id,
    targets,
    types,
    exclude,
    single = false,
    onChange,
    renderExtra,
}: {
    id: string;
    targets: LinkTarget[];
    types: EntityType[];
    exclude?: EntityKey;
    single?: boolean;
    onChange: (targets: LinkTarget[]) => void;
    renderExtra?: (target: LinkTarget, update: (changes: Partial<LinkTarget>) => void) => ReactNode;
}) {
    const remove = (key: EntityKey) => onChange(targets.filter((target) => keyOf(target) !== keyOf(key)));

    const toggle = (key: EntityKey) => {
        if (targets.some((target) => keyOf(target) === keyOf(key))) {
            remove(key);
        } else {
            onChange(single ? [linkTo(key)] : [...targets, linkTo(key)]);
        }
    };

    return (
        <div className="flex flex-col gap-1">
            {targets.map((target) => (
                <div key={keyOf(target)} className="flex min-h-8 items-center gap-2 rounded-lg border px-2">
                    <EntityChip entity={target} className="min-w-0 shrink" />
                    <div className="ml-auto flex shrink-0 items-center gap-1">
                        {renderExtra?.(target, (changes) =>
                            onChange(
                                targets.map((other) =>
                                    keyOf(other) === keyOf(target) ? { ...other, ...changes } : other,
                                ),
                            ),
                        )}
                        <Button variant="ghost" size="icon-xs" aria-label="Lepaskan" onClick={() => remove(target)}>
                            <IconX />
                        </Button>
                    </div>
                </div>
            ))}
            <PickerPopover
                types={types}
                selected={targets}
                exclude={exclude}
                closeOnPick={single}
                onPick={toggle}
                trigger={
                    <Button
                        id={id}
                        variant="outline"
                        size="sm"
                        className="self-start focus:outline-2 focus:outline-offset-1 focus:outline-ring"
                    />
                }
            >
                <IconPlus /> {single && targets.length > 0 ? 'Ganti' : 'Pilih'}
            </PickerPopover>
        </div>
    );
}

interface Props {
    type: EntityType;
    item?: Item;
    query: URLSearchParams;
    onCancel: () => void;
    /** Gets the id of the newest item of the kind, which is the new one after an item was added. */
    onSaved: (newest: number) => void;
    onHasChanges: (hasChanges: boolean) => void;
}

export function ItemForm({ type, item, query, onCancel, onSaved, onHasChanges }: Props) {
    const { label, path, icon: Icon, description, fields, links, gaps = {} } = entities[type];
    const formElement = useRef<HTMLFormElement>(null);
    const form = useForm(() => (item ? editableItem(type, item) : prefilledItem(type, query)));
    const { data, setData, isDirty, processing } = form;
    const errors = form.errors as Record<string, string>;
    const itself = item && { entity_type: type, id: item.id };
    const title = item ? `Ubah ${item.label}` : `Tambah ${label}`;

    const findDnsHost = useDnsHost();
    const [shouldPublish, setShouldPublish] = useState(true);
    const { subdomain_id, record_type, target, proxied } = data.values;
    const isPublishable =
        type === 'dns_record' &&
        (data.lifecycle === 'active' || data.lifecycle === 'deprecated') &&
        (!item || target !== item.values.target || proxied !== item.values.proxied);
    const { isAdmin } = useRole();
    const dnsHost = isPublishable && isAdmin ? findDnsHost(subdomain_id, record_type) : undefined;

    useEffect(() => {
        onHasChanges(isDirty);

        return () => onHasChanges(false);
    }, [isDirty, onHasChanges]);

    useEffect(() => {
        const name = query.get('focus');
        const control = name && (document.getElementById(`field-${name}`) ?? document.getElementById(`link-${name}`));

        if (control) {
            control.focus({ preventScroll: true });
            control.scrollIntoView({ block: 'center' });
        }
    }, []);

    const mark = (name: string, isMarked: boolean) =>
        setData((current) => ({
            ...current,
            not_applicable: isMarked
                ? [...current.not_applicable, name]
                : current.not_applicable.filter((other) => other !== name),
        }));

    const setValue = (field: Field, value: FormValue) =>
        setData((current) => ({
            ...current,
            values: { ...current.values, [field.name]: value },
            not_applicable: current.not_applicable.filter((name) => name !== markOf(field)),
        }));

    const setLinks = ({ rel }: LinkField, targets: LinkTarget[]) =>
        setData((current) => ({
            ...current,
            links: { ...current.links, [rel]: targets },
            not_applicable: current.not_applicable.filter((name) => name !== rel),
        }));

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();

        form.transform(
            (current) => ({ ...toPayload(type, current), ...(dnsHost && { publish: shouldPublish }) }) as never,
        );
        form.submit(item ? 'put' : 'post', item ? `${path}/${item.id}` : path, {
            preserveScroll: true,
            onSuccess: ({ props }) => onSaved(props.newest as number),
            onError: () =>
                requestAnimationFrame(() =>
                    formElement.current?.querySelector<HTMLElement>('[aria-invalid="true"], [role="alert"]')?.focus(),
                ),
        });
    };

    const errorOfLink = (index: number) =>
        Object.entries(errors).find(
            ([name]) => name.startsWith(`details.links.${index}.`) || (name === 'share_pct' && hasShares(index)),
        )?.[1];
    const hasShares = (index: number) => links[index].extra === 'share_pct';

    const shownErrors = [
        ...fields.map((field) => field.name),
        'details.tags',
        'details.notes',
        ...(links.some((link) => link.extra === 'share_pct') ? ['share_pct'] : []),
    ];
    const otherErrors = Object.entries(errors)
        .filter(([name]) => !shownErrors.includes(name) && !name.startsWith('details.links.'))
        .map(([, message]) => message);

    const markButton = (name: string, isBlankNow: boolean) => {
        const isMarked = data.not_applicable.includes(name);

        return (
            (isMarked || isBlankNow) && (
                <Button variant="link" className="h-3 px-0" onClick={() => mark(name, !isMarked)}>
                    {isMarked ? 'Isi' : 'Tidak berlaku'}
                </Button>
            )
        );
    };

    const renderControl = (field: Field, id: string) => {
        const value = data.values[field.name];
        const isInvalid = Boolean(errors[field.name]);
        const blank = field.required ? undefined : field.tracked ? unknown : 'Kosong';

        switch (field.type) {
            case 'choice':
                return (
                    <Choice
                        id={id}
                        value={textOf(value)}
                        choices={field.choices}
                        blank={blank}
                        aria-invalid={isInvalid}
                        onChange={(choice) => setValue(field, choice)}
                    />
                );
            case 'kind':
                return (
                    <KindChoice
                        id={id}
                        category={field.category}
                        value={textOf(value)}
                        blank={blank}
                        aria-invalid={isInvalid}
                        onChange={(kind) => setValue(field, kind)}
                    />
                );
            case 'kinds':
                return (
                    <KindChecklist
                        category={field.category}
                        value={value as string[]}
                        onChange={(kinds) => setValue(field, kinds)}
                    />
                );
            case 'yes_no':
                return (
                    <Choice
                        id={id}
                        value={value === null ? '' : value ? 'yes' : 'no'}
                        choices={{ yes: 'Ya', no: 'Tidak' }}
                        blank={unknown}
                        aria-invalid={isInvalid}
                        onChange={(answer) => setValue(field, answer ? answer === 'yes' : null)}
                    />
                );
            case 'active':
                return (
                    <Choice
                        id={id}
                        value={value ? 'yes' : 'no'}
                        choices={{ yes: 'Aktif', no: 'Tidak aktif' }}
                        onChange={(answer) => setValue(field, answer === 'yes')}
                    />
                );
            case 'entity':
                return (
                    <EntitySelect
                        id={id}
                        type={field.entity}
                        value={value as number | null}
                        exclude={itself}
                        isInvalid={isInvalid}
                        onChange={(choice) => setValue(field, choice)}
                    />
                );
            case 'targets':
                return (
                    <TargetList
                        id={id}
                        types={field.entities}
                        targets={(value as EntityKey[]).map(linkTo)}
                        onChange={(targets) =>
                            setValue(
                                field,
                                targets.map((target) => ({ entity_type: target.entity_type, id: target.id })),
                            )
                        }
                    />
                );
            default: {
                const isNumeric = field.type === 'number' || field.type === 'price';

                return (
                    <Input
                        id={id}
                        type={field.type === 'date' ? 'date' : 'text'}
                        inputMode={isNumeric ? 'numeric' : field.type === 'url' ? 'url' : undefined}
                        autoFocus={field === fields[0]}
                        autoCapitalize="none"
                        autoComplete="off"
                        spellCheck={false}
                        placeholder={field.placeholder}
                        value={textOf(value)}
                        aria-invalid={isInvalid}
                        onChange={({ target }) =>
                            setValue(field, isNumeric ? target.value.replace(/[^\d.]/g, '') : target.value)
                        }
                    />
                );
            }
        }
    };

    const renderExtra = (
        { extra }: LinkField,
        target: LinkTarget,
        update: (changes: Partial<LinkTarget>) => void,
    ): ReactNode => {
        switch (extra) {
            case 'share_pct':
                return (
                    <label className="flex items-center gap-1 text-muted-foreground">
                        <Input
                            className="h-6 w-14 text-right"
                            aria-label="Persen biaya"
                            inputMode="decimal"
                            value={target.share_pct ?? ''}
                            onChange={(event) =>
                                update({ share_pct: event.target.value.replace(/[^\d.]/g, '') || null })
                            }
                        />
                        %
                    </label>
                );
            case 'strength':
                return (
                    <label className="flex cursor-pointer items-center gap-1.5 text-muted-foreground">
                        <Checkbox
                            checked={target.strength === 'hard'}
                            onCheckedChange={(checked) => update({ strength: checked ? 'hard' : null })}
                        />
                        wajib
                    </label>
                );
            case 'dns_url':
                return (
                    <Input
                        className="h-6 w-44"
                        aria-label="Link halaman DNS"
                        inputMode="url"
                        placeholder="Link halaman DNS"
                        value={target.dns_url ?? ''}
                        onChange={(event) => update({ dns_url: event.target.value || null })}
                    />
                );
            default:
                return null;
        }
    };

    return (
        <SidePanel
            label={title}
            onClose={onCancel}
            header={
                <>
                    <Icon className="size-4 shrink-0 text-foreground-secondary" />
                    <h2 className="truncate text-sm font-medium">{title}</h2>
                </>
            }
        >
            <form ref={formElement} noValidate onSubmit={save} className="flex min-h-0 flex-1 flex-col">
                <div className="flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto p-3">
                    {!item && <p className="text-muted-foreground">{description}</p>}
                    {otherErrors.length > 0 && (
                        <p
                            role="alert"
                            tabIndex={-1}
                            className="rounded-lg border border-destructive-border bg-destructive-subtle p-2 text-destructive outline-none"
                        >
                            {otherErrors.join(' ')}
                        </p>
                    )}
                    <div className="flex flex-col gap-4">
                        {fields
                            .filter((field) => isShown(field, data.values))
                            .map((field) => {
                                const id = `field-${field.name}`;
                                const value = data.values[field.name];
                                const isMarked = data.not_applicable.includes(markOf(field));

                                return (
                                    <FormField
                                        key={field.name}
                                        id={id}
                                        label={field.required ? `${field.label} *` : field.label}
                                        error={errors[field.name]}
                                        hint={
                                            field.type === 'price' && value
                                                ? formatMoney(textOf(value), textOf(data.values.currency) || 'IDR')
                                                : field.hint
                                        }
                                        action={field.tracked && markButton(markOf(field), isBlank(value))}
                                    >
                                        {isMarked ? <NotApplicable /> : renderControl(field, id)}
                                    </FormField>
                                );
                            })}
                    </div>
                    {links.length > 0 && (
                        <Section title="Hubungan">
                            {links.map((link, index) => {
                                const id = `link-${link.rel}`;
                                const targets = data.links[link.rel] ?? [];
                                const isMarked = data.not_applicable.includes(link.rel);

                                return (
                                    <FormField
                                        key={link.rel}
                                        id={id}
                                        label={link.label}
                                        hint={link.hint}
                                        error={errorOfLink(index)}
                                        action={link.tracked && markButton(link.rel, targets.length === 0)}
                                    >
                                        {isMarked ? (
                                            <NotApplicable />
                                        ) : (
                                            <TargetList
                                                id={id}
                                                types={link.to}
                                                targets={targets}
                                                exclude={itself}
                                                single={link.single}
                                                onChange={(changed) => setLinks(link, changed)}
                                                renderExtra={(target, update) => renderExtra(link, target, update)}
                                            />
                                        )}
                                    </FormField>
                                );
                            })}
                        </Section>
                    )}
                    <Section title="Lainnya">
                        <FormField id="lifecycle" label="Status">
                            <Choice
                                id="lifecycle"
                                value={data.lifecycle}
                                choices={Object.fromEntries(
                                    lifecycleKeys.map((key) => [
                                        key,
                                        <Badge key={key} variant={lifecycles[key].color}>
                                            {lifecycles[key].label}
                                        </Badge>,
                                    ]),
                                )}
                                onChange={(lifecycle) => setData('lifecycle', lifecycle as Lifecycle)}
                            />
                        </FormField>
                        <FormField id="tags" label="Tag" hint="Pisahkan dengan koma." error={errors['details.tags']}>
                            <Input
                                id="tags"
                                autoComplete="off"
                                value={data.tags}
                                aria-invalid={Boolean(errors['details.tags'])}
                                onChange={(event) => setData('tags', event.target.value)}
                            />
                        </FormField>
                        <FormField
                            id="notes"
                            label="Catatan"
                            hint="Jangan tulis password atau token di sini."
                            error={errors['details.notes']}
                        >
                            <Textarea
                                id="notes"
                                rows={3}
                                value={data.notes}
                                aria-invalid={Boolean(errors['details.notes'])}
                                onChange={(event) => setData('notes', event.target.value)}
                            />
                        </FormField>
                        {Object.keys(gaps).length > 0 && (
                            <FormField
                                id="gaps"
                                label="Memang tidak ada"
                                hint="Yang dicentang tidak akan muncul di Masalah."
                            >
                                {Object.entries(gaps).map(([name, gap]) => (
                                    <label key={name} className="flex w-fit cursor-pointer items-center gap-2">
                                        <Checkbox
                                            checked={data.not_applicable.includes(name)}
                                            onCheckedChange={(checked) => mark(name, checked)}
                                        />
                                        {gap}
                                    </label>
                                ))}
                            </FormField>
                        )}
                    </Section>
                </div>
                <div className="flex shrink-0 flex-wrap items-center justify-end gap-2 border-t border-border-light bg-background-secondary p-2">
                    {dnsHost && (
                        <label className="mr-auto flex cursor-pointer items-center gap-2">
                            <Checkbox checked={shouldPublish} onCheckedChange={setShouldPublish} />
                            <span>
                                Terapkan juga di {dnsHost}
                                <span className="block text-xs text-muted-foreground">
                                    {shouldPublish ? 'Langsung berlaku di internet.' : 'Hanya dicatat di Layer8.'}
                                </span>
                            </span>
                        </label>
                    )}
                    <Button variant="outline" size="sm" onClick={onCancel}>
                        Batal
                    </Button>
                    <Button type="submit" size="sm" disabled={processing}>
                        Simpan
                    </Button>
                </div>
            </form>
        </SidePanel>
    );
}

function NotApplicable() {
    return (
        <p className="flex h-8 items-center rounded-lg border border-dashed px-2 text-foreground-light">
            Tidak berlaku
        </p>
    );
}
