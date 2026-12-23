import { Link, usePage } from '@inertiajs/react';
import {
    IconAlertTriangle,
    IconChevronDown,
    IconFlask,
    IconList,
    IconSearch,
    IconServer,
    type Icon as TablerIcon,
} from '@tabler/icons-react';
import { useTheme } from 'next-themes';

import { viewFromUrl, views, type ViewKey } from '@/components/subdomains/meta';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuGroup,
    DropdownMenuLabel,
    DropdownMenuRadioGroup,
    DropdownMenuRadioItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Kbd } from '@/components/ui/kbd';
import {
    Sidebar,
    SidebarContent,
    SidebarGroup,
    SidebarGroupLabel,
    SidebarHeader,
    SidebarMenu,
    SidebarMenuButton,
    SidebarMenuItem,
} from '@/components/ui/sidebar';

const viewIcons: Record<ViewKey, TablerIcon> = {
    all: IconList,
    production: IconServer,
    staging: IconFlask,
    issues: IconAlertTriangle,
};

export function AppSidebar({ onSearch }: { onSearch: () => void }) {
    const { theme, setTheme } = useTheme();
    const activeView = viewFromUrl(usePage().url);

    return (
        <Sidebar>
            <SidebarHeader className="h-12 justify-center">
                <DropdownMenu>
                    <DropdownMenuTrigger render={<SidebarMenuButton className="w-fit text-foreground" />}>
                        <span className="flex size-4 items-center justify-center rounded-xs bg-foreground text-2xs font-semibold text-background">
                            8
                        </span>
                        Layer8
                        <IconChevronDown className="text-muted-foreground" />
                    </DropdownMenuTrigger>
                    <DropdownMenuContent className="w-40">
                        <DropdownMenuGroup>
                            <DropdownMenuLabel>Tema</DropdownMenuLabel>
                            <DropdownMenuRadioGroup value={theme} onValueChange={setTheme}>
                                <DropdownMenuRadioItem value="system">Sistem</DropdownMenuRadioItem>
                                <DropdownMenuRadioItem value="light">Terang</DropdownMenuRadioItem>
                                <DropdownMenuRadioItem value="dark">Gelap</DropdownMenuRadioItem>
                            </DropdownMenuRadioGroup>
                        </DropdownMenuGroup>
                    </DropdownMenuContent>
                </DropdownMenu>
            </SidebarHeader>
            <SidebarContent>
                <SidebarGroup>
                    <SidebarMenu>
                        <SidebarMenuItem>
                            <SidebarMenuButton onClick={onSearch}>
                                <IconSearch />
                                Cari
                                <Kbd className="ml-auto">⌘K</Kbd>
                            </SidebarMenuButton>
                        </SidebarMenuItem>
                    </SidebarMenu>
                </SidebarGroup>
                <SidebarGroup>
                    <SidebarGroupLabel>Subdomain</SidebarGroupLabel>
                    <SidebarMenu>
                        {(Object.keys(views) as ViewKey[]).map((key) => {
                            const Icon = viewIcons[key];

                            return (
                                <SidebarMenuItem key={key}>
                                    <SidebarMenuButton
                                        isActive={key === activeView}
                                        render={<Link href={views[key].href} />}
                                    >
                                        <Icon />
                                        {views[key].label}
                                    </SidebarMenuButton>
                                </SidebarMenuItem>
                            );
                        })}
                    </SidebarMenu>
                </SidebarGroup>
            </SidebarContent>
        </Sidebar>
    );
}
