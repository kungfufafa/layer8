import { Link } from '@inertiajs/react';
import { IconAlertTriangle, IconArrowUpRight, IconFocus2, IconMinus, IconPlus } from '@tabler/icons-react';
import { Handle, type Node, type NodeProps, Position } from '@xyflow/react';
import { cn } from 'cn';
import { createContext, useContext } from 'react';

import { TopologyIcon } from '@/components/topology/icons';
import { Badge } from '@/components/ui/badge';
import { hrefOf } from '@/lib/navigation';
import { layerColorOf, noProject } from '@/lib/topology';
import type { TopologyItem } from '@/types/topology';

export type TopologyNode = Node<{ item: TopologyItem; isOpen: boolean; isDimmed: boolean }, 'item' | 'box'>;

/** Puts an item in focus, for a group that opens on a click. */
export const FocusContext = createContext<(item: TopologyItem) => void>(() => {});

const dimmed = 'opacity-[0.28]';
const corner =
    'nopan absolute -top-2 flex size-5 items-center justify-center rounded-md border bg-background text-foreground-secondary opacity-0 shadow-sm transition-opacity group-hover/node:opacity-100 hover:text-foreground focus-visible:opacity-100 pointer-coarse:opacity-100';

function Ends() {
    return (
        <>
            <Handle type="target" position={Position.Left} isConnectable={false} className="opacity-0" />
            <Handle type="source" position={Position.Right} isConnectable={false} className="opacity-0" />
        </>
    );
}

function ProblemIcon() {
    return (
        <IconAlertTriangle role="img" aria-label="Ada masalah" className="size-3.5 shrink-0 text-tag-red-foreground" />
    );
}

/** Opens the record behind an item, because a click on the item itself only changes the focus. */
function RecordLink({ item: { entityType, entityId, title } }: { item: TopologyItem }) {
    if (!entityType || entityId === null) {
        return null;
    }

    return (
        <Link
            href={hrefOf({ entity_type: entityType, id: entityId })}
            aria-label={`Buka data ${title}`}
            title="Buka datanya"
            data-export="skip"
            className={cn(corner, '-right-2')}
            onClick={(event) => event.stopPropagation()}
        >
            <IconArrowUpRight className="size-3.5" />
        </Link>
    );
}

/** Shows what stops working together with a group, because a click on the group itself opens it. */
function FocusButton({ item }: { item: TopologyItem }) {
    const focus = useContext(FocusContext);

    return (
        <button
            type="button"
            aria-label={`Lihat dampak ${item.title}`}
            title="Lihat yang terdampak"
            data-export="skip"
            className={cn(corner, 'right-4 cursor-pointer')}
            onClick={(event) => {
                event.stopPropagation();
                focus(item);
            }}
        >
            <IconFocus2 className="size-3.5" />
        </button>
    );
}

export function ItemNode({ data: { item, isDimmed } }: NodeProps<TopologyNode>) {
    return (
        <div className={cn('group/node relative size-full transition-opacity', isDimmed && dimmed)}>
            <button
                type="button"
                title={[item.title, item.subtitle, item.scale].filter(Boolean).join('\n')}
                className={cn(
                    'flex size-full cursor-pointer flex-col justify-center gap-1 rounded-md border border-border-strong bg-background px-2 text-left focus-visible:outline-2 focus-visible:outline-ring',
                    item.problem && 'border-destructive',
                )}
            >
                <span className="flex w-full items-center gap-1">
                    <TopologyIcon name={item.icon} className={cn('size-4 shrink-0', layerColorOf(item.layer))} />
                    {item.project !== noProject && (
                        <Badge variant="gray" className="ml-auto h-4 min-w-0 shrink px-1 text-2xs">
                            <span className="truncate">{item.project}</span>
                        </Badge>
                    )}
                    {item.problem && (
                        <span className={cn('flex', item.project === noProject && 'ml-auto')}>
                            <ProblemIcon />
                        </span>
                    )}
                </span>
                <span className="w-full truncate text-xs font-medium">{item.title}</span>
                <span className={cn('w-full truncate text-2xs text-muted-foreground', item.mono && 'font-mono')}>
                    {item.subtitle}
                </span>
                {item.scale && <span className="w-full truncate text-2xs text-foreground-secondary">{item.scale}</span>}
            </button>
            <RecordLink item={item} />
            <Ends />
        </div>
    );
}

export function GroupNode({ data: { item, isOpen, isDimmed } }: NodeProps<TopologyNode>) {
    const Toggle = isOpen ? IconMinus : IconPlus;

    return (
        <div
            className={cn(
                'group/node relative size-full cursor-pointer rounded-lg border border-border-strong transition-opacity',
                isOpen ? 'bg-accent-lighter' : 'bg-background-tertiary shadow-xs',
                item.problem && 'border-destructive',
                isDimmed && dimmed,
            )}
        >
            <button
                type="button"
                aria-expanded={isOpen}
                title={`${item.title}\n${item.subtitle}`}
                className={cn(
                    'flex w-full cursor-pointer items-center gap-2 rounded-lg px-2 text-left focus-visible:outline-2 focus-visible:outline-ring',
                    isOpen ? 'h-10' : 'h-full',
                )}
            >
                <TopologyIcon name={item.icon} className={cn('size-4 shrink-0', layerColorOf(item.layer))} />
                <span className="flex min-w-0 flex-1 flex-col">
                    <span className="flex items-center gap-1 text-xs font-medium">
                        <span className="truncate">{item.title}</span>
                        {item.count !== null && <span className="shrink-0 text-foreground-light">{item.count}</span>}
                        {item.problem && <ProblemIcon />}
                    </span>
                    <span className="flex min-w-0 items-center gap-1 text-2xs text-muted-foreground">
                        <span className={cn('truncate', item.mono && 'font-mono')}>{item.subtitle}</span>
                        {item.project !== noProject && (
                            <Badge variant="gray" className="h-4 min-w-0 shrink px-1 text-2xs">
                                <span className="truncate">{item.project}</span>
                            </Badge>
                        )}
                    </span>
                </span>
                <span className="flex size-5 shrink-0 items-center justify-center rounded-md border border-border-strong bg-background text-foreground-secondary">
                    <Toggle className="size-3" />
                </span>
            </button>
            {item.entityId !== null && <FocusButton item={item} />}
            <RecordLink item={item} />
            <Ends />
        </div>
    );
}
