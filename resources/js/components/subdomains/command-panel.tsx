import { router } from '@inertiajs/react';
import { IconDeviceDesktop, IconList, IconMoon, IconSun, IconWorld } from '@tabler/icons-react';
import { useTheme } from 'next-themes';

import { IconBox } from '@/components/icon-box';
import { SidePanel } from '@/components/side-panel';
import { views } from '@/components/subdomains/meta';
import { Command, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList } from '@/components/ui/command';
import type { Subdomain } from '@/types/subdomain';

const themes = [
    { value: 'system', label: 'Tema sistem', icon: IconDeviceDesktop },
    { value: 'light', label: 'Tema terang', icon: IconSun },
    { value: 'dark', label: 'Tema gelap', icon: IconMoon },
];

interface Props {
    subdomains: Subdomain[];
    onSelect: (subdomain: Subdomain) => void;
    onClose: () => void;
}

export function CommandPanel({ subdomains, onSelect, onClose }: Props) {
    const { setTheme } = useTheme();

    return (
        <SidePanel
            label="Pencarian"
            onClose={onClose}
            header={<span className="text-sm font-medium text-foreground-secondary">Cari atau jalankan perintah</span>}
        >
            <Command className="min-h-0 flex-1 rounded-none! bg-transparent">
                <CommandInput autoFocus placeholder="Ketik apa saja..." />
                <CommandList className="max-h-none flex-1">
                    <CommandEmpty>Tidak ada hasil.</CommandEmpty>
                    <CommandGroup heading="Subdomain">
                        {subdomains.map((subdomain) => (
                            <CommandItem
                                key={subdomain.id}
                                value={subdomain.name}
                                keywords={subdomain.hops.map((hop) => hop.name)}
                                onSelect={() => onSelect(subdomain)}
                            >
                                <IconBox icon={IconWorld} />
                                {subdomain.name}
                            </CommandItem>
                        ))}
                    </CommandGroup>
                    <CommandGroup heading="Buka tampilan">
                        {Object.values(views).map((view) => (
                            <CommandItem key={view.href} value={view.label} onSelect={() => router.visit(view.href)}>
                                <IconBox icon={IconList} />
                                {view.label}
                            </CommandItem>
                        ))}
                    </CommandGroup>
                    <CommandGroup heading="Tema">
                        {themes.map((theme) => (
                            <CommandItem key={theme.value} value={theme.label} onSelect={() => setTheme(theme.value)}>
                                <IconBox icon={theme.icon} />
                                {theme.label}
                            </CommandItem>
                        ))}
                    </CommandGroup>
                </CommandList>
            </Command>
        </SidePanel>
    );
}
