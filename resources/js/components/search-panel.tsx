import { router } from '@inertiajs/react';
import { IconDeviceDesktop, IconMoon, IconRoute, IconSun } from '@tabler/icons-react';
import { useTheme } from 'next-themes';
import { useMemo } from 'react';

import { IconBox } from '@/components/icon-box';
import { EntityIcon } from '@/components/inventory/entity-icon';
import { SidePanel } from '@/components/side-panel';
import {
    Command,
    CommandEmpty,
    CommandGroup,
    CommandInput,
    CommandItem,
    CommandList,
    CommandShortcut,
} from '@/components/ui/command';
import { useDirectory } from '@/hooks/use-directory';
import { useRole } from '@/hooks/use-role';
import { entities } from '@/lib/entities';
import { keyOf, splitTags } from '@/lib/inventory';
import { addLinkOf, connectLinks, hrefOf, menuItemOf, pages, pathOf } from '@/lib/navigation';
import type { EntityType } from '@/types/inventory';

const themes = [
    { value: 'system', label: 'Tema sistem', icon: IconDeviceDesktop },
    { value: 'light', label: 'Tema terang', icon: IconSun },
    { value: 'dark', label: 'Tema gelap', icon: IconMoon },
];

const actions = [
    { label: 'Tambah jalur', href: '/paths/create', icon: IconRoute },
    ...Object.values(connectLinks),
    ...(Object.keys(entities) as EntityType[])
        .map(addLinkOf)
        .map((link) => ({ ...link, label: `Tambah ${link.label}` })),
];

export function SearchPanel({ onClose }: { onClose: () => void }) {
    const { setTheme } = useTheme();
    const { listings } = useDirectory();
    const { canEdit, canOpen } = useRole();

    const visit = (href: string) => {
        onClose();
        router.visit(href);
    };

    const items = useMemo(
        () =>
            listings.map((listing) => {
                const key = keyOf(listing);
                const type = entities[listing.entity_type].label;

                return {
                    key,
                    label: listing.label,
                    entity_type: listing.entity_type,
                    type,
                    href: hrefOf(listing),
                    keywords: [type, listing.label, key, ...splitTags(listing.tags ?? '')],
                };
            }),
        [listings],
    );
    const allowedActions = canEdit ? actions.filter(({ href }) => canOpen(href)) : [];

    return (
        <SidePanel
            label="Pencarian"
            onClose={onClose}
            header={<span className="text-sm font-medium text-foreground-secondary">Cari atau buka halaman</span>}
        >
            <Command className="min-h-0 flex-1 rounded-none! bg-transparent">
                <CommandInput autoFocus placeholder="Domain, IP, server, project, tag..." />
                <CommandList className="max-h-none flex-1">
                    <CommandEmpty>Tidak ada hasil.</CommandEmpty>
                    <CommandGroup heading="Halaman">
                        {pages
                            .filter(({ href }) => canOpen(href))
                            .map(({ label, href, icon }) => (
                                <CommandItem key={href} value={`halaman ${label}`} onSelect={() => visit(href)}>
                                    <IconBox icon={icon} hue={menuItemOf(href)?.hue} />
                                    {label}
                                </CommandItem>
                            ))}
                    </CommandGroup>
                    <CommandGroup heading="Inventaris">
                        {items.map(({ key, label, entity_type, type, href, keywords }) => (
                            <CommandItem
                                key={key}
                                value={`${label} ${key}`}
                                keywords={keywords}
                                onSelect={() => visit(href)}
                            >
                                <EntityIcon type={entity_type} label={label} size="lg" />
                                <span className="truncate">{label}</span>
                                <CommandShortcut className="shrink-0">{type}</CommandShortcut>
                            </CommandItem>
                        ))}
                    </CommandGroup>
                    {allowedActions.length > 0 && (
                        <CommandGroup heading="Tambah dan hubungkan">
                            {allowedActions.map(({ label, href, icon }) => (
                                <CommandItem key={href} value={label} onSelect={() => visit(href)}>
                                    <IconBox icon={icon} hue={menuItemOf(pathOf(href))?.hue} />
                                    {label}
                                </CommandItem>
                            ))}
                        </CommandGroup>
                    )}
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
