import { router } from '@inertiajs/react';
import { IconArrowRight, IconCloudUpload, IconDotsVertical, IconEyeOff } from '@tabler/icons-react';
import { cn } from 'cn';

import { EntityChip } from '@/components/inventory/entity-chip';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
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
import type { Difference } from '@/types/inventory';

interface Props {
    difference: Difference;
    isSelected: boolean;
    onSelect: (isSelected: boolean) => void;
    onPublish: () => void;
}

export function DifferenceRow({ difference, isSelected, onSelect, onPublish }: Props) {
    const { key, source, kind, entity, entity_type, label, field, ignored_id } = difference;
    const { icon: Icon, label: type } = entities[entity_type];
    const [recorded, observed] = sidesOf(difference);
    const reverseAction = reverseActionOf(difference);

    return (
        <li
            data-selected={isSelected || undefined}
            className="flex items-start gap-2.5 border-b border-border-light px-2 py-2.5 data-selected:bg-primary-subtle"
        >
            {ignored_id === null && (
                <Checkbox
                    className="mt-1"
                    aria-label={`Pilih ${label}`}
                    checked={isSelected}
                    onCheckedChange={onSelect}
                />
            )}
            <div className="flex min-w-0 flex-1 gap-2.5 max-md:flex-col max-md:items-start">
                <div className="flex min-w-0 flex-1 flex-col gap-1">
                    <p className="flex min-w-0 flex-wrap items-center gap-1.5">
                        {entity ? (
                            <EntityChip entity={entity} />
                        ) : (
                            <Badge variant="secondary" title={`${type}: ${label}`}>
                                <Icon /> <span className="truncate">{label}</span>
                            </Badge>
                        )}
                        <Badge variant={differenceKinds[kind].color}>{differenceKinds[kind].label}</Badge>
                        <span className="text-xs text-muted-foreground">di {source}</span>
                    </p>
                    <p className="pl-1 wrap-anywhere">
                        <span className="text-muted-foreground">
                            {field ? labelOfField(entity_type, field) : type}:{' '}
                        </span>
                        <span
                            className={cn(
                                'text-muted-foreground',
                                kind === 'changed' && difference.recorded !== null && 'line-through',
                            )}
                        >
                            {recorded}
                        </span>
                        <IconArrowRight aria-label="menjadi" className="mx-1.5 inline size-3.5 text-foreground-light" />
                        <span>{observed}</span>
                    </p>
                </div>
                {ignored_id === null ? (
                    <span className="flex shrink-0 gap-1">
                        <Button variant="outline" size="sm" onClick={() => applyDifferences([key])}>
                            {actionOf(difference)}
                        </Button>
                        <DropdownMenu>
                            <DropdownMenuTrigger
                                render={
                                    <Button variant="ghost" size="icon-sm" aria-label={`Pilihan lain untuk ${label}`} />
                                }
                            >
                                <IconDotsVertical />
                            </DropdownMenuTrigger>
                            <DropdownMenuContent align="end" className="w-auto">
                                {reverseAction && (
                                    <DropdownMenuItem onClick={onPublish}>
                                        <IconCloudUpload /> {reverseAction} di {source}
                                    </DropdownMenuItem>
                                )}
                                <DropdownMenuItem onClick={() => ignoreDifferences([key])}>
                                    <IconEyeOff /> Abaikan
                                </DropdownMenuItem>
                            </DropdownMenuContent>
                        </DropdownMenu>
                    </span>
                ) : (
                    <Button
                        variant="outline"
                        size="sm"
                        onClick={() => router.delete(`/ignored-differences/${ignored_id}`, { preserveScroll: true })}
                    >
                        Tampilkan lagi
                    </Button>
                )}
            </div>
        </li>
    );
}
