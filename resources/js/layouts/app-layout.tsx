import type { Icon as TablerIcon } from '@tabler/icons-react';
import type { ReactNode } from 'react';

import { AppSidebar } from '@/components/app-sidebar';
import { SidebarInset, SidebarProvider, SidebarTrigger } from '@/components/ui/sidebar';

interface Props {
    icon: TablerIcon;
    title: string;
    actions?: ReactNode;
    panel?: ReactNode;
    onSearch: () => void;
    children: ReactNode;
}

export function AppLayout({ icon: Icon, title, actions, panel, onSearch, children }: Props) {
    return (
        <SidebarProvider>
            <AppSidebar onSearch={onSearch} />
            <SidebarInset className="h-svh min-w-0 bg-sidebar pr-3 pb-3 max-md:pl-3">
                <header className="flex h-12 shrink-0 items-center gap-2">
                    <SidebarTrigger className="md:hidden" />
                    <Icon className="size-4 text-foreground-secondary" />
                    <h1 className="text-sm font-medium">{title}</h1>
                    <div className="ml-auto flex items-center gap-2">{actions}</div>
                </header>
                <div className="relative flex min-h-0 flex-1 gap-2">
                    <section className="flex min-w-0 flex-1 flex-col overflow-hidden rounded-lg border bg-background">
                        {children}
                    </section>
                    {panel}
                </div>
            </SidebarInset>
        </SidebarProvider>
    );
}
