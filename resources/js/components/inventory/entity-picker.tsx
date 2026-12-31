import { router } from '@inertiajs/react';
import { IconPlus, IconSelector, IconX } from '@tabler/icons-react';
import { defaultFilter } from 'cmdk';
import { cn } from 'cn';
import { type ReactElement, type ReactNode, useState } from 'react';
import { toast } from 'sonner';

import { EntityIcon } from '@/components/inventory/entity-icon';
import { Button } from '@/components/ui/button';
import { Command, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList } from '@/components/ui/command';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { useDirectory } from '@/hooks/use-directory';
import { useRole } from '@/hooks/use-role';
import { entities } from '@/lib/entities';
import { hiddenLabel, keyOf } from '@/lib/inventory';
import { blankItem, toPayload } from '@/lib/items';
import type { EntityKey, EntityType, Listing } from '@/types/inventory';

/** How many items of a kind a picker shows at once, so that it opens quickly among thousands. Typing finds the rest. */
const shownAtOnce = 50;

interface PickerProps {
    types: EntityType[];
    selected: EntityKey[];
    exclude?: EntityKey;
    trigger: ReactElement;
    closeOnPick?: boolean;
    onPick: (key: EntityKey) => void;
    children: ReactNode;
}

/** A searchable list of items. Kinds that only need a name can be added from here as well. */
export function PickerPopover({
    types,
    selected,
    exclude,
    trigger,
    closeOnPick = true,
    onPick,
    children,
}: PickerProps) {
    const { listings } = useDirectory();
    const [isOpen, setIsOpen] = useState(false);
    const [search, setSearch] = useState('');
    const [isAdding, setIsAdding] = useState(false);

    const picked = new Set(selected.map(keyOf));
    const excluded = exclude && keyOf(exclude);
    const isOffered = (listing: Listing) =>
        keyOf(listing) !== excluded && (listing.lifecycle !== 'decommissioned' || picked.has(keyOf(listing)));

    const text = search.trim();
    const addable = types.length === 1 && entities[types[0]].quickAdd;
    const isListed =
        isOpen &&
        listings.some(
            ({ entity_type, label }) => entity_type === types[0] && label.toLowerCase() === text.toLowerCase(),
        );

    /** The items of each kind that match what was typed, the best first, as the list of the picker ranked them. */
    const matches = isOpen
        ? types
              .map((type) => {
                  const options = listings
                      .filter((listing) => listing.entity_type === type && isOffered(listing))
                      .map((listing) => ({
                          listing,
                          score: text ? defaultFilter(`${listing.label} ${keyOf(listing)}`, text) : 1,
                      }))
                      .filter(({ score }) => score > 0)
                      .sort((a, b) => b.score - a.score);

                  return { type, options, best: options[0]?.score ?? 0 };
              })
              .sort((a, b) => b.best - a.best)
        : [];

    const pick = (key: EntityKey) => {
        onPick(key);
        setSearch('');

        if (closeOnPick) {
            setIsOpen(false);
        }
    };

    const add = (type: EntityType, field: string) => {
        const data = blankItem(type);
        data.values[field] = text;

        router.post(entities[type].path, toPayload(type, data), {
            preserveScroll: true,
            onStart: () => setIsAdding(true),
            onFinish: () => setIsAdding(false),
            onError: (errors) => toast.error(Object.values(errors).join(' ')),
            onSuccess: ({ props }) => {
                const ids = (props.directory as Listing[])
                    .filter(({ entity_type }) => entity_type === type)
                    .map(({ id }) => id);

                pick({ entity_type: type, id: Math.max(...ids) });
            },
        });
    };

    return (
        <Popover open={isOpen} onOpenChange={setIsOpen}>
            <PopoverTrigger render={trigger}>{children}</PopoverTrigger>
            <PopoverContent align="start" className="w-80 max-w-[90vw]">
                <Command className="rounded-none!" shouldFilter={false}>
                    <CommandInput placeholder="Cari..." value={search} onValueChange={setSearch} />
                    <CommandList>
                        {!addable && <CommandEmpty>Tidak ada yang cocok.</CommandEmpty>}
                        {matches.map(({ type, options }) => {
                            const { label } = entities[type];
                            const rest = options.length - shownAtOnce;

                            return (
                                options.length > 0 && (
                                    <CommandGroup key={type} heading={types.length > 1 ? label : undefined}>
                                        {options.slice(0, shownAtOnce).map(({ listing }) => (
                                            <CommandItem
                                                key={listing.id}
                                                value={`${listing.label} ${keyOf(listing)}`}
                                                data-checked={picked.has(keyOf(listing))}
                                                onSelect={() => pick({ entity_type: type, id: listing.id })}
                                            >
                                                <EntityIcon type={type} label={listing.label} size="md" />{' '}
                                                <span className="truncate">{listing.label}</span>
                                            </CommandItem>
                                        ))}
                                        {rest > 0 && (
                                            <CommandItem disabled value={`lainnya ${type}`}>
                                                <span className="text-foreground-light">
                                                    {rest} lainnya. Ketik untuk mencarinya.
                                                </span>
                                            </CommandItem>
                                        )}
                                    </CommandGroup>
                                )
                            );
                        })}
                        {addable && (
                            <CommandGroup forceMount>
                                <CommandItem
                                    forceMount
                                    value={`tambah ${types[0]}`}
                                    disabled={!text || isListed || isAdding}
                                    onSelect={() => add(types[0], addable)}
                                >
                                    <IconPlus />
                                    <span className="truncate">
                                        {text && !isListed
                                            ? `Tambah “${text}”`
                                            : `Ketik nama untuk menambah ${entities[types[0]].label.toLowerCase()}`}
                                    </span>
                                </CommandItem>
                            </CommandGroup>
                        )}
                    </CommandList>
                </Command>
            </PopoverContent>
        </Popover>
    );
}

interface EntitySelectProps {
    id: string;
    type: EntityType;
    value: number | null;
    exclude?: EntityKey;
    isInvalid: boolean;
    onChange: (value: number | null) => void;
}

export function EntitySelect({ id, type, value, exclude, isInvalid, onChange }: EntitySelectProps) {
    const { find } = useDirectory();
    const { seesEveryClient } = useRole();
    const { label } = entities[type];
    const selected = value ? [{ entity_type: type, id: value }] : [];

    return (
        <div className="flex items-center gap-1">
            <PickerPopover
                types={[type]}
                selected={selected}
                exclude={exclude}
                onPick={(key) => onChange(key.id)}
                trigger={
                    <Button
                        id={id}
                        variant="outline"
                        aria-invalid={isInvalid}
                        className={cn(
                            'min-w-0 flex-1 justify-start border-input font-normal',
                            value ? 'text-foreground' : 'text-foreground-light',
                        )}
                    />
                }
            >
                <EntityIcon type={type} label={selected.length > 0 ? find(selected[0])?.label : undefined} size="md" />
                <span className="truncate">
                    {selected.length > 0
                        ? (find(selected[0])?.label ?? (seesEveryClient ? `#${value}` : hiddenLabel))
                        : `Pilih ${label.charAt(0).toLowerCase()}${label.slice(1)}`}
                </span>
                <IconSelector className="ml-auto text-muted-foreground" />
            </PickerPopover>
            {value && (
                <Button variant="ghost" size="icon-sm" aria-label="Kosongkan" onClick={() => onChange(null)}>
                    <IconX />
                </Button>
            )}
        </div>
    );
}
