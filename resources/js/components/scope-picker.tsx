import { IconFilter, IconSelector, IconX } from '@tabler/icons-react';
import { useRef, useState } from 'react';

import { EntityIcon } from '@/components/inventory/entity-icon';
import { Command, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList } from '@/components/ui/command';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { SidebarMenuAction, SidebarMenuButton, SidebarMenuItem } from '@/components/ui/sidebar';
import { useDirectory } from '@/hooks/use-directory';
import { useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { keyOf } from '@/lib/inventory';
import type { EntityKey, Listing } from '@/types/inventory';

export function ScopePicker() {
    const [isOpen, setIsOpen] = useState(false);
    const trigger = useRef<HTMLButtonElement>(null);
    const { listings } = useDirectory();
    const { scope, setScope } = useScope();
    const { seesEveryClient } = useRole();

    const clients = listings.filter(({ entity_type }) => entity_type === 'client');
    const projectsOf = new Map<number, Listing[]>();

    for (const listing of listings) {
        if (listing.client_id !== null) {
            projectsOf.set(listing.client_id, [...(projectsOf.get(listing.client_id) ?? []), listing]);
        }
    }

    const choices = clients.flatMap((client) => [client, ...(projectsOf.get(client.id) ?? [])]);
    const everything = seesEveryClient ? 'Semua klien' : clients.length === 1 ? clients[0].label : 'Semua klien Anda';

    const choose = (key: EntityKey | null) => {
        setScope(key);
        setIsOpen(false);
    };

    if (choices.length === 0) {
        return null;
    }

    return (
        <SidebarMenuItem>
            <Popover open={isOpen} onOpenChange={setIsOpen}>
                <PopoverTrigger ref={trigger} render={<SidebarMenuButton isActive={Boolean(scope)} />}>
                    {scope ? <EntityIcon type={scope.entity_type} label={scope.label} /> : <IconFilter />}
                    <span className="truncate">{scope?.label ?? everything}</span>
                    {!scope && <IconSelector className="ml-auto text-muted-foreground" />}
                </PopoverTrigger>
                <PopoverContent align="start" className="w-64">
                    <Command className="rounded-none!">
                        <CommandInput placeholder="Cari klien atau project..." />
                        <CommandList>
                            <CommandEmpty>Tidak ada klien atau project.</CommandEmpty>
                            <CommandGroup>
                                <CommandItem value={everything} data-checked={!scope} onSelect={() => choose(null)}>
                                    {everything}
                                </CommandItem>
                                {choices.map((choice) => {
                                    const key = keyOf(choice);

                                    return (
                                        <CommandItem
                                            key={key}
                                            value={`${choice.label} ${key}`}
                                            className={choice.entity_type === 'project' ? 'pl-5' : undefined}
                                            data-checked={scope && keyOf(scope) === key}
                                            onSelect={() => choose(choice)}
                                        >
                                            <EntityIcon type={choice.entity_type} label={choice.label} size="md" />
                                            <span className="truncate">{choice.label}</span>
                                        </CommandItem>
                                    );
                                })}
                            </CommandGroup>
                        </CommandList>
                    </Command>
                </PopoverContent>
            </Popover>
            {scope && (
                <SidebarMenuAction
                    aria-label={seesEveryClient ? 'Tampilkan semua klien' : `Tampilkan ${everything.toLowerCase()}`}
                    title={seesEveryClient ? 'Tampilkan semua klien' : `Tampilkan ${everything.toLowerCase()}`}
                    onClick={() => {
                        // This button goes away with the scope, and would take the focus along.
                        trigger.current?.focus();
                        setScope(null);
                    }}
                >
                    <IconX />
                </SidebarMenuAction>
            )}
        </SidebarMenuItem>
    );
}
