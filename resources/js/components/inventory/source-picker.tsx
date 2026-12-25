import { IconSelector } from '@tabler/icons-react';
import { cn } from 'cn';
import { useState } from 'react';

import { SourceIcon } from '@/components/inventory/source-icon';
import { Button } from '@/components/ui/button';
import { Command, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList } from '@/components/ui/command';
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
import { sourceGroups, sources } from '@/lib/sources';
import type { Source } from '@/types/inventory';

interface Props {
    id: string;
    value: Source | null;
    isInvalid: boolean;
    onChange: (source: Source) => void;
}

export function SourcePicker({ id, value, isInvalid, onChange }: Props) {
    const [isOpen, setIsOpen] = useState(false);

    const choose = (source: Source) => {
        onChange(source);
        setIsOpen(false);
    };

    return (
        <Popover open={isOpen} onOpenChange={setIsOpen}>
            <PopoverTrigger
                render={
                    <Button
                        id={id}
                        variant="outline"
                        aria-invalid={isInvalid}
                        className={cn(
                            'w-full justify-start border-input font-normal',
                            value ? 'text-foreground' : 'text-foreground-light',
                        )}
                    />
                }
            >
                {value && <SourceIcon source={value} className="size-4" />}
                <span className="truncate">{value ? sources[value].label : 'Pilih penyedia'}</span>
                <IconSelector className="ml-auto text-muted-foreground" />
            </PopoverTrigger>
            <PopoverContent align="start" className="w-80 max-w-[90vw]">
                <Command className="rounded-none!">
                    <CommandInput placeholder="Cari penyedia, router, atau panel..." />
                    <CommandList>
                        <CommandEmpty>Tidak ada yang cocok.</CommandEmpty>
                        {sourceGroups.map((name) => (
                            <CommandGroup key={name} heading={name}>
                                {(Object.keys(sources) as Source[])
                                    .filter((source) => sources[source].group === name)
                                    .map((source) => {
                                        const { label, aliases = [] } = sources[source];

                                        return (
                                            <CommandItem
                                                key={source}
                                                value={label}
                                                keywords={[name, ...aliases]}
                                                data-checked={source === value}
                                                onSelect={() => choose(source)}
                                            >
                                                <SourceIcon source={source} className="size-4" /> {label}
                                            </CommandItem>
                                        );
                                    })}
                            </CommandGroup>
                        ))}
                    </CommandList>
                </Command>
            </PopoverContent>
        </Popover>
    );
}
