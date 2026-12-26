import { IconFilter, IconSelector } from '@tabler/icons-react';
import { useState } from 'react';

import { Command, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList } from '@/components/ui/command';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { SidebarMenuButton, SidebarMenuItem } from '@/components/ui/sidebar';
import { useDirectory } from '@/hooks/use-directory';
import { useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { entities } from '@/lib/entities';
import { keyOf } from '@/lib/inventory';
import type { EntityKey } from '@/types/inventory';

export function ScopePicker() {
    const [isOpen, setIsOpen] = useState(false);
    const { listings } = useDirectory();
    const { scope, setScope } = useScope();
    const { seesEveryClient } = useRole();

    const clients = listings.filter(({ entity_type }) => entity_type === 'client');
    const choices = clients.flatMap((client) => [
        client,
        ...listings.filter(({ client_id }) => client_id === client.id),
    ]);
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
                <PopoverTrigger render={<SidebarMenuButton isActive={Boolean(scope)} />}>
                    <IconFilter />
                    <span className="truncate">{scope?.label ?? everything}</span>
                    <IconSelector className="ml-auto text-muted-foreground" />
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
                                    const Icon = entities[choice.entity_type].icon;
                                    const key = keyOf(choice);

                                    return (
                                        <CommandItem
                                            key={key}
                                            value={`${choice.label} ${key}`}
                                            className={choice.entity_type === 'project' ? 'pl-5' : undefined}
                                            data-checked={scope && keyOf(scope) === key}
                                            onSelect={() => choose(choice)}
                                        >
                                            <Icon /> <span className="truncate">{choice.label}</span>
                                        </CommandItem>
                                    );
                                })}
                            </CommandGroup>
                        </CommandList>
                    </Command>
                </PopoverContent>
            </Popover>
        </SidebarMenuItem>
    );
}
