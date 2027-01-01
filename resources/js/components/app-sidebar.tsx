import { Link, router, usePage } from '@inertiajs/react';
import {
    IconApi,
    IconChevronDown,
    IconKey,
    IconLogout,
    IconSearch,
    IconSelector,
    IconSparkles,
    IconUserCircle,
} from '@tabler/icons-react';
import { cn } from 'cn';
import { useTheme } from 'next-themes';

import { LogoMark } from '@/components/logo';
import { ScopePicker } from '@/components/scope-picker';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuGroup,
    DropdownMenuItem,
    DropdownMenuLabel,
    DropdownMenuRadioGroup,
    DropdownMenuRadioItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Kbd } from '@/components/ui/kbd';
import {
    Sidebar,
    SidebarContent,
    SidebarFooter,
    SidebarGroup,
    SidebarGroupLabel,
    SidebarHeader,
    SidebarMenu,
    SidebarMenuButton,
    SidebarMenuItem,
    useSidebar,
} from '@/components/ui/sidebar';
import { useChatPanel } from '@/hooks/use-chat-panel';
import { useRole } from '@/hooks/use-role';
import { useSearch } from '@/hooks/use-search';
import { holds, menu, pathOf } from '@/lib/navigation';
import { hues } from '@/lib/sections';

export function AppSidebar() {
    const { theme, setTheme } = useTheme();
    const { url, props } = usePage();
    const { setOpenMobile } = useSidebar();
    const { setIsSearching } = useSearch();
    const { setIsChatting } = useChatPanel();
    const { isAdmin, seesEveryClient } = useRole();
    const path = pathOf(url);

    return (
        <Sidebar>
            <SidebarHeader className="h-12 justify-center">
                <DropdownMenu>
                    <DropdownMenuTrigger render={<SidebarMenuButton className="w-fit text-foreground" />}>
                        <LogoMark />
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
                            <SidebarMenuButton
                                onClick={() => {
                                    setOpenMobile(false);
                                    setIsSearching(true);
                                }}
                            >
                                <IconSearch />
                                Cari
                                <Kbd className="ml-auto">⌘K</Kbd>
                            </SidebarMenuButton>
                        </SidebarMenuItem>
                        <SidebarMenuItem>
                            <SidebarMenuButton
                                onClick={() => {
                                    setOpenMobile(false);
                                    setIsChatting(true);
                                }}
                            >
                                <IconSparkles />
                                Tanya AI
                                <Kbd className="ml-auto">⌘J</Kbd>
                            </SidebarMenuButton>
                        </SidebarMenuItem>
                        <ScopePicker />
                    </SidebarMenu>
                </SidebarGroup>
                {menu.map((group, index) => (
                    <SidebarGroup key={index}>
                        {group.label && <SidebarGroupLabel>{group.label}</SidebarGroupLabel>}
                        <SidebarMenu>
                            {group.items
                                .filter((item) => isAdmin || !item.isForAdmins)
                                .filter((item) => seesEveryClient || !item.isForEveryClient)
                                .map((item) => (
                                    <SidebarMenuItem key={item.label}>
                                        <SidebarMenuButton
                                            isActive={holds(item, path)}
                                            render={
                                                <Link href={item.pages[0].href} onClick={() => setOpenMobile(false)} />
                                            }
                                        >
                                            {item.hue ? (
                                                <span
                                                    className={cn(
                                                        'flex size-5 shrink-0 items-center justify-center rounded-[5px] corner-round',
                                                        hues[item.hue].tile,
                                                    )}
                                                >
                                                    <item.icon className="size-3.5!" />
                                                </span>
                                            ) : (
                                                <item.icon />
                                            )}
                                            {item.label}
                                        </SidebarMenuButton>
                                    </SidebarMenuItem>
                                ))}
                        </SidebarMenu>
                    </SidebarGroup>
                ))}
            </SidebarContent>
            <SidebarFooter>
                <DropdownMenu>
                    <DropdownMenuTrigger render={<SidebarMenuButton />}>
                        <IconUserCircle />
                        <span className="truncate">{props.user?.name}</span>
                        <IconSelector className="ml-auto text-muted-foreground" />
                    </DropdownMenuTrigger>
                    <DropdownMenuContent side="top" className="w-52">
                        <DropdownMenuGroup>
                            <DropdownMenuLabel className="truncate">{props.user?.email}</DropdownMenuLabel>
                            <DropdownMenuItem
                                render={<Link href="/password/edit" onClick={() => setOpenMobile(false)} />}
                            >
                                <IconKey /> Password dan login dua langkah
                            </DropdownMenuItem>
                            <DropdownMenuItem render={<Link href="/api-tokens" onClick={() => setOpenMobile(false)} />}>
                                <IconApi /> Token API
                            </DropdownMenuItem>
                            <DropdownMenuItem onClick={() => router.post('/logout')}>
                                <IconLogout /> Keluar
                            </DropdownMenuItem>
                        </DropdownMenuGroup>
                    </DropdownMenuContent>
                </DropdownMenu>
            </SidebarFooter>
        </Sidebar>
    );
}
