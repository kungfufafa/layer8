import { Link, router, usePage } from '@inertiajs/react';
import {
    IconAlertTriangle,
    IconChecks,
    IconCircleCheck,
    IconCopy,
    IconExternalLink,
    IconFocus2,
    IconHistory,
    IconInfoCircle,
    IconPencil,
    IconPlus,
    IconRoute,
    IconSitemap,
    IconTrash,
} from '@tabler/icons-react';

import { CopyButton } from '@/components/copy-block';
import { AttributeValue, iconOf } from '@/components/inventory/attributes';
import { EntityChip, EntityChips } from '@/components/inventory/entity-chip';
import { EntityIcon } from '@/components/inventory/entity-icon';
import { Row } from '@/components/inventory/facts';
import { ItemFacts } from '@/components/inventory/item-facts';
import { LifecycleStatus } from '@/components/inventory/lifecycle-status';
import { MarkChecked } from '@/components/inventory/mark-checked';
import { isHttpUrl } from '@/components/inventory/operational-links';
import { PathSteps } from '@/components/inventory/path-steps';
import { ProblemList } from '@/components/inventory/problem-list';
import { SpecFacts } from '@/components/inventory/server-facts';
import { SidePanel } from '@/components/side-panel';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { connections, entities } from '@/lib/entities';
import { formatDate, formatDateTime, keyOf, splitTags } from '@/lib/inventory';
import { isShown, textOf, valueOf } from '@/lib/items';
import type { EntityKey, EntityType, Item, Problem } from '@/types/inventory';

/** The field that holds the title without what a list adds to it, such as the network of an IP. */
const copiedTitles: Partial<Record<EntityType, string>> = { domain: 'name', subdomain: 'hostname', ip: 'address' };

function groupRelated(type: EntityType, item: Item) {
    const { fields, links } = entities[type];
    const shown = [...fields.map(({ name }) => name), ...links.map(({ rel }) => rel as string), 'protects'];
    const groups = new Map<string, EntityKey[]>();

    for (const { via, outgoing, entity } of item.related) {
        if (outgoing && shown.includes(via)) {
            continue;
        }

        const label = connections[via]?.[outgoing ? 0 : 1] ?? via;
        const group = groups.get(label) ?? [];

        if (!group.some((other) => keyOf(other) === keyOf(entity))) {
            groups.set(label, [...group, entity]);
        }
    }

    return [...groups];
}

function ExternalLink({ href, children }: { href: string; children: string }) {
    return (
        <Button
            variant="outline"
            size="sm"
            nativeButton={false}
            render={<a href={href} target="_blank" rel="noreferrer" />}
        >
            <IconExternalLink /> {children}
        </Button>
    );
}

interface Props {
    type: EntityType;
    item: Item;
    problems: Problem[];
    onEdit: () => void;
    onDelete: () => void;
    onClose: () => void;
}

export function ItemPanel({ type, item, problems, onEdit, onDelete, onClose }: Props) {
    const { canEdit: mayEdit } = useRole();
    const canEdit = mayEdit && item.changeable;
    const { url } = usePage();
    const tab = new URLSearchParams(url.split('?')[1]).get('tab');
    const { label, fields, links, children = {} } = entities[type];
    const related = groupRelated(type, item);
    const relatedCount = related.reduce((count, [, keys]) => count + keys.length, 0);
    const tags = splitTags(item.values.tags);
    const values = Object.fromEntries(fields.map((field) => [field.name, valueOf(item, field)]));
    const { trace, care, specs, connection } = item.facts ?? {};
    const copiedTitle = textOf(values[copiedTitles[type] ?? '']);
    const publicIp = connection ? '' : textOf(values.recorded_public_ip);

    const additions = [
        ...Object.entries(children).map(([child, field]) => ({
            type: child as EntityType,
            query: `${field}=${item.id}`,
        })),
        ...(entities.subscription.links[0].to.includes(type) && type !== 'provider'
            ? [{ type: 'subscription' as const, query: `covers=${type}:${item.id}` }]
            : []),
    ];

    return (
        <SidePanel
            label={`Detail ${item.label}`}
            onClose={onClose}
            header={
                <>
                    <span role="img" aria-label={label} className="flex shrink-0">
                        <EntityIcon type={type} label={item.label} size="md" />
                    </span>
                    <h2 className="truncate text-sm font-medium" title={item.label}>
                        {item.label}
                    </h2>
                    {copiedTitle && <CopyButton label={`Salin ${copiedTitle}`} text={copiedTitle} />}
                    <LifecycleStatus lifecycle={item.values.lifecycle} className="ml-auto" />
                </>
            }
        >
            <Tabs key={tab} defaultValue={tab ?? (trace ? 'path' : 'details')} className="min-h-0 flex-1 gap-0">
                <TabsList variant="line" className="shrink-0 px-2">
                    {trace && (
                        <TabsTrigger value="path">
                            <IconRoute /> Jalur
                        </TabsTrigger>
                    )}
                    <TabsTrigger value="details">
                        <IconInfoCircle /> Detail
                    </TabsTrigger>
                    <TabsTrigger value="related">
                        <IconSitemap /> Terkait
                        {relatedCount > 0 && <span className="text-foreground-light">{relatedCount}</span>}
                    </TabsTrigger>
                    {problems.length > 0 && (
                        <TabsTrigger value="problems">
                            <IconAlertTriangle /> Masalah
                            <span className="text-foreground-light">{problems.length}</span>
                        </TabsTrigger>
                    )}
                </TabsList>
                {trace && (
                    <TabsContent value="path" className="overflow-y-auto p-3">
                        <PathSteps trace={trace} />
                    </TabsContent>
                )}
                <TabsContent value="details" className="flex flex-col gap-5 overflow-y-auto p-3">
                    {specs && <SpecFacts specs={specs} />}
                    <dl className="flex flex-col gap-1">
                        {[...fields.filter((field) => isShown(field, values)), ...links].map((attribute) => {
                            const AttributeIcon = iconOf(attribute);

                            return (
                                <Row
                                    key={'rel' in attribute ? attribute.rel : attribute.name}
                                    label={
                                        <>
                                            <AttributeIcon className="size-4 shrink-0" />
                                            <span className="truncate" title={attribute.label}>
                                                {attribute.label}
                                            </span>
                                        </>
                                    }
                                >
                                    <AttributeValue item={item} attribute={attribute} />
                                    {publicIp && 'name' in attribute && attribute.name === 'recorded_public_ip' && (
                                        <CopyButton label="Salin IP publik" text={publicIp} />
                                    )}
                                </Row>
                            );
                        })}
                    </dl>
                    <div className="flex flex-col gap-1.5 text-xs text-muted-foreground">
                        {item.confirmed && (
                            <p className="flex items-center gap-1">
                                <IconCircleCheck className="size-4 shrink-0 text-tag-green-foreground" />
                                Cocok dengan {item.confirmed.source}, dibaca {formatDateTime(item.confirmed.at)}
                            </p>
                        )}
                        <div className="flex flex-wrap items-center gap-2">
                            <IconChecks className="size-4 shrink-0" />
                            <span className="min-w-0 flex-1">
                                {item.checked
                                    ? `Dicek oleh ${item.checked.by || 'Sistem'}, ${formatDateTime(item.checked.at)}`
                                    : 'Belum pernah dicek'}
                            </span>
                            {canEdit && <MarkChecked items={[{ entity_type: type, id: item.id }]} />}
                        </div>
                    </div>
                    <ItemFacts item={item} isDomain={type === 'domain'} />
                    {tags.length > 0 && (
                        <section className="flex flex-col gap-1.5">
                            <h3 className="font-medium">Tag</h3>
                            <p className="flex flex-wrap gap-1">
                                {tags.map((tag) => (
                                    <Badge key={tag}>{tag}</Badge>
                                ))}
                            </p>
                        </section>
                    )}
                    {item.values.notes && (
                        <section className="flex flex-col gap-1.5">
                            <h3 className="font-medium">Catatan</h3>
                            <p className="wrap-anywhere whitespace-pre-wrap">{item.values.notes}</p>
                        </section>
                    )}
                </TabsContent>
                <TabsContent value="related" className="flex flex-col gap-4 overflow-y-auto p-3">
                    {related.length === 0 && item.relations.length === 0 && (
                        <p className="text-muted-foreground">Belum ada yang terhubung ke {label.toLowerCase()} ini.</p>
                    )}
                    {related.map(([group, keys]) => (
                        <section key={group} className="flex flex-col gap-1.5">
                            <h3 className="text-xs text-muted-foreground">{group}</h3>
                            <EntityChips entities={keys} />
                        </section>
                    ))}
                    {item.relations.length > 0 && (
                        <section className="flex min-w-0 flex-col gap-1.5">
                            <div className="flex flex-wrap items-center justify-between gap-2">
                                <h3 className="text-xs text-muted-foreground">Hubungan yang dicatat</h3>
                                {canEdit && (
                                    <MarkChecked
                                        relations={item.relations.map(({ id }) => id)}
                                        label="Semua hubungan sudah dicek"
                                    />
                                )}
                            </div>
                            <ul className="flex flex-col gap-1">
                                {item.relations.map((relation) => (
                                    <li
                                        key={relation.id}
                                        className="flex min-h-7 min-w-0 flex-wrap items-center gap-x-2"
                                    >
                                        <span className="w-28 shrink-0 truncate text-xs text-muted-foreground">
                                            {links.find(({ rel }) => rel === relation.rel_type)?.label ??
                                                connections[relation.rel_type]?.[0] ??
                                                relation.rel_type}
                                        </span>
                                        <EntityChip entity={relation.to} className="max-w-full min-w-0" />
                                        <span className="ml-auto flex shrink-0 items-center gap-1 text-xs text-foreground-light">
                                            {relation.last_verified
                                                ? `dicek ${formatDate(relation.last_verified)}`
                                                : 'belum dicek'}
                                            {canEdit && (
                                                <MarkChecked
                                                    relations={[relation.id]}
                                                    iconLabel="Hubungan ini sudah dicek"
                                                />
                                            )}
                                        </span>
                                    </li>
                                ))}
                            </ul>
                        </section>
                    )}
                    {canEdit && additions.length > 0 && (
                        <div className="flex flex-wrap gap-2">
                            {additions.map((addition) => (
                                <Button
                                    key={addition.type}
                                    variant="outline"
                                    size="sm"
                                    nativeButton={false}
                                    render={<Link href={`${entities[addition.type].path}?add&${addition.query}`} />}
                                >
                                    <IconPlus /> Tambah {entities[addition.type].label}
                                </Button>
                            ))}
                        </div>
                    )}
                </TabsContent>
                <TabsContent value="problems" className="overflow-y-auto p-3">
                    <ProblemList problems={problems} />
                </TabsContent>
            </Tabs>
            <div className="flex shrink-0 flex-wrap gap-2 border-t border-border-light bg-background-secondary p-2">
                {canEdit && (
                    <Button variant="outline" size="sm" onClick={onDelete}>
                        <IconTrash /> Hapus
                    </Button>
                )}
                {mayEdit && !item.changeable && (
                    <p className="self-center text-xs text-muted-foreground">
                        Dipakai klien lain juga. Minta admin untuk mengubahnya.
                    </p>
                )}
                <Button
                    variant="outline"
                    size="sm"
                    className="mr-auto"
                    nativeButton={false}
                    render={<Link href={`/changes?item=${type}:${item.id}`} />}
                >
                    <IconHistory /> Riwayat
                </Button>
                {isHttpUrl(item.values.runbook_url) && (
                    <ExternalLink href={item.values.runbook_url}>Runbook</ExternalLink>
                )}
                {isHttpUrl(item.values.incident_url) && (
                    <ExternalLink href={item.values.incident_url}>Insiden</ExternalLink>
                )}
                {(type === 'client' || type === 'project') && <FocusButton type={type} id={item.id} />}
                {type === 'subdomain' && mayEdit && (
                    <Button
                        variant="outline"
                        size="sm"
                        nativeButton={false}
                        render={<Link href={`/paths/create?from=${item.id}`} />}
                    >
                        <IconCopy /> Duplikat jalur
                    </Button>
                )}
                {care?.dns_url && <ExternalLink href={care.dns_url}>Atur DNS</ExternalLink>}
                {care?.renewal_url && <ExternalLink href={care.renewal_url}>Perpanjang</ExternalLink>}
                {type === 'subscription' && typeof item.values.renewal_url === 'string' && (
                    <ExternalLink href={item.values.renewal_url}>Perpanjang</ExternalLink>
                )}
                {type === 'provider' && typeof item.values.manage_url === 'string' && (
                    <ExternalLink href={item.values.manage_url}>Buka panel</ExternalLink>
                )}
                {canEdit && (
                    <Button size="sm" onClick={onEdit}>
                        <IconPencil /> Ubah
                    </Button>
                )}
            </div>
        </SidePanel>
    );
}

/** Narrows everything down to a client or project, and opens what is happening there. */
function FocusButton({ type, id }: { type: 'client' | 'project'; id: number }) {
    const { scope, setScope } = useScope();

    if (scope?.entity_type === type && scope.id === id) {
        return null;
    }

    return (
        <Button
            variant="outline"
            size="sm"
            // Only once Beranda is open, because the inventory lists itself again for a new scope, which would cancel this visit.
            onClick={() => router.visit('/', { onSuccess: () => setScope({ entity_type: type, id }) })}
        >
            <IconFocus2 /> {type === 'client' ? 'Fokus ke klien ini' : 'Fokus ke project ini'}
        </Button>
    );
}
