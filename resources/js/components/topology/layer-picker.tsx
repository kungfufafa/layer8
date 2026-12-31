import { IconStack2 } from '@tabler/icons-react';
import { cn } from 'cn';

import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuCheckboxItem,
    DropdownMenuContent,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { layerColorOf, layerKeys, layers } from '@/lib/topology';
import type { TopologyLayer } from '@/types/topology';

interface Props {
    hidden: TopologyLayer[];
    onChange: (hidden: TopologyLayer[]) => void;
}

export function LayerPicker({ hidden, onChange }: Props) {
    return (
        <DropdownMenu>
            <DropdownMenuTrigger render={<Button variant="outline" size="sm" />}>
                <IconStack2 /> Layer
                {hidden.length > 0 && (
                    <span className="text-muted-foreground">
                        {layerKeys.length - hidden.length}/{layerKeys.length}
                    </span>
                )}
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start" className="w-40">
                {layerKeys.map((layer) => (
                    <DropdownMenuCheckboxItem
                        key={layer}
                        checked={!hidden.includes(layer)}
                        onCheckedChange={(isShown) =>
                            onChange(isShown ? hidden.filter((other) => other !== layer) : [...hidden, layer])
                        }
                    >
                        <span
                            aria-hidden
                            className={cn('size-2 shrink-0 rounded-full bg-current', layerColorOf(layer))}
                        />
                        {layers[layer]}
                    </DropdownMenuCheckboxItem>
                ))}
            </DropdownMenuContent>
        </DropdownMenu>
    );
}
