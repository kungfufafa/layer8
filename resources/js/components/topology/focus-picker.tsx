import { IconFocus2, IconSelector, IconX } from '@tabler/icons-react';
import { useState } from 'react';

import { Button } from '@/components/ui/button';
import { Command, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList } from '@/components/ui/command';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import type { TopologyFocus } from '@/lib/topology';
import type { TopologyView } from '@/types/topology';

interface Props {
    subdomains: TopologyView['subdomains'];
    focus: TopologyFocus | null;
    onFocus: (subdomain: number) => void;
    onClear: () => void;
}

const everything = 'Semua jalur';

export function FocusPicker({ subdomains, focus, onFocus, onClear }: Props) {
    const [isOpen, setIsOpen] = useState(false);
    const subdomain = focus && 'subdomain' in focus ? focus.subdomain : null;
    const label = focus && 'node' in focus ? focus.node.title : subdomains.find(({ id }) => id === subdomain)?.host;

    const choose = (action: () => void) => {
        action();
        setIsOpen(false);
    };

    return (
        <div className="flex min-w-0 items-center gap-1">
            <Popover open={isOpen} onOpenChange={setIsOpen}>
                <PopoverTrigger
                    render={<Button variant="outline" size="sm" className="min-w-0" aria-label="Fokus subdomain" />}
                >
                    <IconFocus2 />
                    <span className="max-w-56 truncate">{label ?? everything}</span>
                    <IconSelector />
                </PopoverTrigger>
                <PopoverContent align="start" className="w-72">
                    <Command className="rounded-none!">
                        <CommandInput placeholder="Fokus ke subdomain..." />
                        <CommandList>
                            <CommandEmpty>Tidak ada subdomain dengan nama itu.</CommandEmpty>
                            <CommandGroup>
                                <CommandItem value={everything} data-checked={!focus} onSelect={() => choose(onClear)}>
                                    {everything}
                                </CommandItem>
                                {subdomains.map(({ id, host }) => (
                                    <CommandItem
                                        key={id}
                                        value={host}
                                        data-checked={id === subdomain}
                                        onSelect={() => choose(() => onFocus(id))}
                                    >
                                        <span className="truncate">{host}</span>
                                    </CommandItem>
                                ))}
                            </CommandGroup>
                        </CommandList>
                    </Command>
                </PopoverContent>
            </Popover>
            {focus && (
                <Button variant="ghost" size="icon-sm" aria-label="Hapus fokus" title="Hapus fokus" onClick={onClear}>
                    <IconX />
                </Button>
            )}
        </div>
    );
}
