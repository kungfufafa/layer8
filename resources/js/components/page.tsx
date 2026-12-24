import { Head, Link } from '@inertiajs/react';
import { IconSearch, IconSparkles, type Icon as TablerIcon } from '@tabler/icons-react';
import { cn } from 'cn';
import { type ReactNode, useEffect } from 'react';

import { SearchPanel } from '@/components/search-panel';
import { Button } from '@/components/ui/button';
import { Kbd } from '@/components/ui/kbd';
import { SidebarTrigger } from '@/components/ui/sidebar';
import { useChatPanel } from '@/hooks/use-chat-panel';
import { useSearch } from '@/hooks/use-search';

interface Props {
    icon: TablerIcon;
    title: string;
    /** What the page belongs to, shown in front of the title instead of the icon where there is room. */
    parents?: { label: string; href?: string }[];
    actions?: ReactNode;
    panel?: ReactNode;
    onClosePanel?: () => void;
    children: ReactNode;
}

export function Page({ icon: Icon, title, parents = [], actions, panel, onClosePanel, children }: Props) {
    const { isSearching, setIsSearching } = useSearch();
    const { isChatting, setIsChatting } = useChatPanel();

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
                <Icon className={cn('size-4 text-foreground-secondary', parents.length > 0 && 'md:hidden')} />
                {parents.map(({ label, href }) => (
                    <span
                        key={label}
                        className={cn('flex shrink-0 gap-2 text-muted-foreground', !href && 'max-md:hidden')}
                    >
                        {href ? (
                            <Link href={href} className="hover:text-foreground">
                                {label}
                            </Link>
                        ) : (
                            label
                        )}
                        <span aria-hidden>/</span>
                    </span>
                ))}
                <h1 className="truncate text-sm font-medium">{title}</h1>
                <div className="ml-auto flex items-center gap-2">
                    {actions}
                    <Button variant="outline" size="sm" onClick={() => setIsSearching(!isSearching)}>
                        <IconSearch /> Cari <Kbd className="max-md:hidden">⌘K</Kbd>
                    </Button>
                    {!isChatting && (
                        <Button variant="outline" size="sm" onClick={() => setIsChatting(true)}>
                            <IconSparkles /> <span className="max-md:sr-only">Tanya AI</span>
                        </Button>
                    )}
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

interface SectionsProps {
    /** Leaves room for tables with many columns. */
    isWide?: boolean;
    children: ReactNode;
}

/** A centered column of sections, for pages that are read from top to bottom instead of scanned as one table. */
export function Sections({ isWide = false, children }: SectionsProps) {
    return (
        <div className="min-h-0 flex-1 overflow-y-auto">
            <div
                className={cn(
                    'mx-auto flex flex-col gap-10 px-4 py-6 md:px-5 md:py-8',
                    isWide ? 'max-w-6xl' : 'max-w-[740px]',
                )}
            >
                {children}
            </div>
        </div>
    );
}

export function Section({ title, description, children }: { title: string; description: string; children: ReactNode }) {
    return (
        <section aria-label={title} className="flex flex-col gap-4">
            <div className="flex flex-col gap-1">
                <h2 className="font-semibold">{title}</h2>
                <p className="text-muted-foreground">{description}</p>
            </div>
            {children}
        </section>
    );
}
