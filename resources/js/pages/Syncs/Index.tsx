import { router } from '@inertiajs/react';
import { IconArrowRight, IconCircleCheck, IconPlus, IconRefresh } from '@tabler/icons-react';
import { cn } from 'cn';
import { useState } from 'react';

import { AccountForm } from '@/components/inventory/account-form';
import { EntityChip } from '@/components/inventory/entity-chip';
import { LinkedAccountCard } from '@/components/inventory/linked-account-card';
import { PublishDifference } from '@/components/inventory/publish-difference';
import { Empty, Page, Toolbar } from '@/components/page';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import {
    actionOf,
    applyDifferences,
    differenceKinds,
    ignoreDifferences,
    labelOfField,
    reverseActionOf,
    sidesOf,
} from '@/lib/differences';
import { entities } from '@/lib/entities';
import type { Difference, DifferenceKind, LinkedAccount } from '@/types/inventory';

interface Props {
    accounts: LinkedAccount[];
    differences: Difference[];
}

type View = 'all' | DifferenceKind | 'ignored';

const views: Record<View, { label: string; includes: (difference: Difference) => boolean }> = {
    all: { label: 'Semua', includes: ({ ignored_id }) => ignored_id === null },
    missing: {
        label: differenceKinds.missing.label,
        includes: (it) => it.ignored_id === null && it.kind === 'missing',
    },
    changed: {
        label: differenceKinds.changed.label,
        includes: (it) => it.ignored_id === null && it.kind === 'changed',
    },
    gone: { label: differenceKinds.gone.label, includes: (it) => it.ignored_id === null && it.kind === 'gone' },
    ignored: { label: 'Diabaikan', includes: ({ ignored_id }) => ignored_id !== null },
};

export default function Index({ accounts, differences }: Props) {
    const [view, setView] = useState<View>('all');
    const [selected, setSelected] = useState<string[]>([]);
    const [isChecking, setIsChecking] = useState(false);
    const [publishing, setPublishing] = useState<Difference | null>(null);
    const [isLinking, setIsLinking] = useState(false);

    const isConnected = accounts.length > 0;
    const rows = differences.filter(views[view].includes);
    const selectedKeys = rows.filter(({ key }) => selected.includes(key)).map(({ key }) => key);
    const allSelected = rows.length > 0 && selectedKeys.length === rows.length;
    const clearSelection = () => setSelected([]);

    const check = () =>
        router.post(
            '/syncs',
            {},
            {
                preserveScroll: true,
                onStart: () => setIsChecking(true),
                onFinish: () => setIsChecking(false),
            },
        );

    return (
        <Page
            icon={IconRefresh}
            title="Sinkronisasi"
            actions={
                isConnected && (
                    <>
                        <Button variant="outline" size="sm" onClick={() => setIsLinking(true)}>
                            <IconPlus /> <span className="max-md:sr-only">Hubungkan akun</span>
                        </Button>
                        <Button size="sm" disabled={isChecking} onClick={check}>
                            <IconRefresh className={cn(isChecking && 'animate-spin')} />
                            {isChecking ? 'Mengecek...' : 'Cek sekarang'}
                        </Button>
                    </>
                )
            }
        >
            <div className="min-h-0 flex-1 overflow-y-auto">
                {isConnected && (
                    <div className="grid gap-2 p-3 md:grid-cols-2">
                        {accounts.map((account) => (
                            <LinkedAccountCard key={account.id} account={account} accounts={accounts} />
                        ))}
                    </div>
                )}

                {differences.length > 0 && (
                    <Toolbar label="Perbedaan" count={rows.length}>
                        {selectedKeys.length > 0 && (
                            <span className="ml-2 flex items-center gap-2 text-xs font-normal text-primary">
                                {selectedKeys.length} dipilih
                                <Button size="sm" onClick={() => applyDifferences(selectedKeys, clearSelection)}>
                                    Samakan Layer8
                                </Button>
                                <Button
                                    variant="outline"
                                    size="sm"
                                    onClick={() => ignoreDifferences(selectedKeys, clearSelection)}
                                >
                                    Abaikan
                                </Button>
                            </span>
                        )}
                        <Tabs
                            value={view}
                            onValueChange={(value) => {
                                setView(value as View);
                                clearSelection();
                            }}
                            className="ml-auto max-w-full overflow-x-auto"
                        >
                            <TabsList>
                                {Object.entries(views).map(([key, { label, includes }]) => (
                                    <TabsTrigger key={key} value={key}>
                                        {label}
                                        <span className="text-foreground-light">
                                            {differences.filter(includes).length}
                                        </span>
                                    </TabsTrigger>
                                ))}
                            </TabsList>
                        </Tabs>
                    </Toolbar>
                )}

                {rows.length > 0 ? (
                    <div className="pl-3">
                        <Table className="border-t border-border-light">
                            <TableHeader>
                                <TableRow>
                                    {view !== 'ignored' && (
                                        <TableHead className="w-8 border-r-0">
                                            <Checkbox
                                                aria-label="Pilih semua"
                                                checked={allSelected}
                                                indeterminate={selectedKeys.length > 0 && !allSelected}
                                                onCheckedChange={(checked) =>
                                                    setSelected(checked ? rows.map(({ key }) => key) : [])
                                                }
                                            />
                                        </TableHead>
                                    )}
                                    <TableHead>Item</TableHead>
                                    <TableHead>Status</TableHead>
                                    <TableHead>Tercatat → kenyataannya</TableHead>
                                    <TableHead>Sumber</TableHead>
                                    <TableHead />
                                </TableRow>
                            </TableHeader>
                            <TableBody>
                                {rows.map((difference) => (
                                    <DifferenceRow
                                        key={difference.key}
                                        difference={difference}
                                        isSelected={selected.includes(difference.key)}
                                        onPublish={() => setPublishing(difference)}
                                        onSelect={(isSelected) =>
                                            setSelected((current) =>
                                                isSelected
                                                    ? [...current, difference.key]
                                                    : current.filter((key) => key !== difference.key),
                                            )
                                        }
                                    />
                                ))}
                            </TableBody>
                        </Table>
                    </div>
                ) : (
                    <Empty>
                        {!isConnected ? (
                            <>
                                <p className="max-w-sm">
                                    Hubungkan akun Hostinger atau Cloudflare. Setelah itu domain, DNS, server, dan
                                    langganannya dibaca otomatis tiap jam, dan DNS-nya bisa diatur langsung dari Layer8.
                                </p>
                                <Button size="sm" onClick={() => setIsLinking(true)}>
                                    <IconPlus /> Hubungkan akun
                                </Button>
                            </>
                        ) : accounts.every(({ synced_at }) => synced_at === null) ? (
                            <p>Belum pernah dicek. Klik “Cek sekarang” untuk mulai.</p>
                        ) : (
                            <>
                                <IconCircleCheck className="size-6 text-tag-green-foreground" />
                                <p>Tidak ada perbedaan di sini.</p>
                            </>
                        )}
                    </Empty>
                )}
            </div>
            {isLinking && <AccountForm accounts={accounts} onClose={() => setIsLinking(false)} />}
            {publishing && <PublishDifference difference={publishing} onClose={() => setPublishing(null)} />}
        </Page>
    );
}

interface RowProps {
    difference: Difference;
    isSelected: boolean;
    onSelect: (isSelected: boolean) => void;
    onPublish: () => void;
}

function DifferenceRow({ difference, isSelected, onSelect, onPublish }: RowProps) {
    const { key, source, kind, entity, entity_type, label, field, ignored_id } = difference;
    const { icon: Icon, label: type } = entities[entity_type];
    const [recorded, observed] = sidesOf(difference);
    const reverseAction = reverseActionOf(difference);

    return (
        <TableRow data-state={isSelected ? 'selected' : undefined} className="data-[state=selected]:bg-primary-subtle">
            {ignored_id === null && (
                <TableCell className="border-r-0">
                    <Checkbox aria-label={`Pilih ${label}`} checked={isSelected} onCheckedChange={onSelect} />
                </TableCell>
            )}
            <TableCell className="max-w-72">
                {entity ? (
                    <EntityChip entity={entity} />
                ) : (
                    <Badge title={`${type}: ${label}`} className="max-w-full">
                        <Icon /> <span className="truncate">{label}</span>
                    </Badge>
                )}
            </TableCell>
            <TableCell>
                <Badge variant={differenceKinds[kind].color}>{differenceKinds[kind].label}</Badge>
            </TableCell>
            <TableCell className="min-w-64 whitespace-normal">
                <span className="flex flex-wrap items-center gap-x-1.5 py-1 wrap-anywhere">
                    <span className="text-muted-foreground">{field ? labelOfField(entity_type, field) : type}:</span>
                    <span
                        className={cn(
                            'text-muted-foreground',
                            kind === 'changed' && difference.recorded !== null && 'line-through',
                        )}
                    >
                        {recorded}
                    </span>
                    <IconArrowRight aria-label="menjadi" className="size-3.5 shrink-0 text-foreground-light" />
                    <span>{observed}</span>
                </span>
            </TableCell>
            <TableCell className="text-muted-foreground">{source}</TableCell>
            <TableCell>
                <span className="flex gap-1">
                    {ignored_id === null ? (
                        <>
                            <Button variant="outline" size="sm" onClick={() => applyDifferences([key])}>
                                {actionOf(difference)}
                            </Button>
                            {reverseAction && (
                                <Button variant="outline" size="sm" onClick={onPublish}>
                                    {reverseAction} di {source}
                                </Button>
                            )}
                            <Button variant="ghost" size="sm" onClick={() => ignoreDifferences([key])}>
                                Abaikan
                            </Button>
                        </>
                    ) : (
                        <Button
                            variant="outline"
                            size="sm"
                            onClick={() =>
                                router.delete(`/ignored-differences/${ignored_id}`, { preserveScroll: true })
                            }
                        >
                            Tampilkan lagi
                        </Button>
                    )}
                </span>
            </TableCell>
        </TableRow>
    );
}
