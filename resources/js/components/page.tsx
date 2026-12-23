import { Head } from '@inertiajs/react';
import { IconSearch, type Icon as TablerIcon } from '@tabler/icons-react';
import { type ReactNode, useEffect } from 'react';

import { SearchPanel } from '@/components/search-panel';
import { Button } from '@/components/ui/button';
import { Kbd } from '@/components/ui/kbd';
import { SidebarTrigger } from '@/components/ui/sidebar';
import { useSearch } from '@/hooks/use-search';

interface Props {
    icon: TablerIcon;
    title: string;
    actions?: ReactNode;
    panel?: ReactNode;
    onClosePanel?: () => void;
    children: ReactNode;
}

export function Page({ icon: Icon, title, actions, panel, onClosePanel, children }: Props) {
    const { isSearching, setIsSearching } = useSearch();

    useEffect(() => {
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key !== 'Escape' || event.defaultPrevented) {
                return;
            }

            if (isSearching) {
                setIsSearching(false);
            } else {
                onClosePanel?.();
            }
        };

        document.addEventListener('keydown', onKeyDown);

        return () => document.removeEventListener('keydown', onKeyDown);
    });

    return (
        <>
            <Head title={`${title} - Layer8`} />
            <header className="flex h-12 shrink-0 items-center gap-2">
                <SidebarTrigger className="md:hidden" />
                <Icon className="size-4 text-foreground-secondary" />
                <h1 className="truncate text-sm font-medium">{title}</h1>
                <div className="ml-auto flex items-center gap-2">
                    {actions}
                    <Button variant="outline" size="sm" onClick={() => setIsSearching(!isSearching)}>
                        <IconSearch /> Cari <Kbd className="max-md:hidden">⌘K</Kbd>
                    </Button>
                </div>
            </header>
            <div className="relative flex min-h-0 flex-1 gap-2">
                <section className="flex min-w-0 flex-1 flex-col overflow-hidden rounded-lg border bg-background">
                    {children}
                </section>
                {/* An open form stays mounted while searching, so that nothing typed is lost. */}
                <div className={isSearching ? 'hidden' : 'contents'}>{panel}</div>
                {isSearching && <SearchPanel onClose={() => setIsSearching(false)} />}
            </div>
        </>
    );
}

/** The bar above a list, with its name, the number of items, and its controls. */
export function Toolbar({ label, count, children }: { label: string; count?: number; children?: ReactNode }) {
    return (
        <div className="flex min-h-10 shrink-0 flex-wrap items-center gap-1 px-3 max-md:py-1.5 font-medium text-foreground-secondary">
            {label}
            {count !== undefined && <span className="text-foreground-light">· {count}</span>}
            {children}
        </div>
    );
}

export function Empty({ children }: { children: ReactNode }) {
    return (
        <div className="flex flex-col items-center gap-3 px-6 py-10 text-center text-muted-foreground">{children}</div>
    );
}
