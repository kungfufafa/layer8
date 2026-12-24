import { type ReactNode, useEffect, useMemo, useState } from 'react';

import { AppSidebar } from '@/components/app-sidebar';
import { SidebarInset, SidebarProvider } from '@/components/ui/sidebar';
import { SearchContext } from '@/hooks/use-search';

export function AppLayout({ children }: { children: ReactNode }) {
    const [isSearching, setIsSearching] = useState(false);
    const search = useMemo(() => ({ isSearching, setIsSearching }), [isSearching]);

    useEffect(() => {
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key.toLowerCase() === 'k' && (event.metaKey || event.ctrlKey)) {
                event.preventDefault();
                setIsSearching((current) => !current);
            }
        };

        document.addEventListener('keydown', onKeyDown);

        return () => document.removeEventListener('keydown', onKeyDown);
    }, []);

    return (
        <SearchContext value={search}>
            <SidebarProvider>
                <AppSidebar />
                <SidebarInset className="h-svh min-w-0 bg-sidebar pr-3 pb-3 max-md:pl-3">{children}</SidebarInset>
            </SidebarProvider>
        </SearchContext>
    );
}
