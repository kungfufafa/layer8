import { Head, Link, usePage } from '@inertiajs/react';
import { IconArrowLeft, IconSearch, IconSparkles, type Icon as TablerIcon } from '@tabler/icons-react';
import { cn } from 'cn';
import { type ReactNode, type Ref, useEffect } from 'react';

import { PageTabs } from '@/components/page-tabs';
import { SearchPanel } from '@/components/search-panel';
import { Button } from '@/components/ui/button';
import { Kbd } from '@/components/ui/kbd';
import { SidebarTrigger, useSidebar } from '@/components/ui/sidebar';
import { useBackLink } from '@/hooks/use-back-link';
import { useChatPanel } from '@/hooks/use-chat-panel';
import { useSearch } from '@/hooks/use-search';
import { menuItemOf, pathOf } from '@/lib/navigation';
import { hues } from '@/lib/sections';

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
    const { state } = useSidebar();
    const back = useBackLink();
    const { url, props } = usePage();
    const menuItem = menuItemOf(pathOf(url));
    const hasTabs = menuItem !== undefined && menuItem.pages.length > 1;
    /** What the sidebar offers already, as long as it's there. */
    const besidesSidebar = cn(state === 'expanded' && 'md:hidden');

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
            <header className="flex min-h-12 shrink-0 items-center gap-2 max-md:flex-wrap max-md:gap-y-0 max-md:pb-1.5">
                <SidebarTrigger className={besidesSidebar} />
                {props.user?.is_new ? (
                    <Button size="sm" nativeButton={false} render={<Link href="/onboarding" />}>
                        <IconArrowLeft /> Kembali ke panduan
                    </Button>
                ) : (
                    back && (
                        <Button variant="ghost" size="sm" nativeButton={false} render={<Link href={back.href} />}>
                            <IconArrowLeft /> {back.label}
                        </Button>
                    )
                )}
                <Icon
                    className={cn(
                        'size-4 shrink-0',
                        menuItem?.hue ? hues[menuItem.hue].text : 'text-foreground-secondary',
                        (parents.length > 0 || hasTabs) && 'md:hidden',
                        back && hasTabs && 'max-md:hidden',
                    )}
                />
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
                <h1
                    className={cn(
                        'truncate text-sm font-medium',
                        hasTabs && 'md:sr-only',
                        back && hasTabs && 'max-md:sr-only',
                    )}
                >
                    {title}
                </h1>
                {hasTabs && (
                    <PageTabs item={menuItem} className="max-md:order-last max-md:w-full md:min-w-0 md:flex-1" />
                )}
                <div className="ml-auto flex shrink-0 items-center gap-2 max-md:h-12">
                    {actions}
                    <Button
                        variant="outline"
                        size="sm"
                        className={besidesSidebar}
                        onClick={() => setIsSearching(!isSearching)}
                    >
                        <IconSearch /> <span className="max-md:sr-only">Cari</span>{' '}
                        <Kbd className="max-md:hidden">⌘K</Kbd>
                    </Button>
                    {!isChatting && (
                        <Button
                            variant="outline"
                            size="sm"
                            className={besidesSidebar}
                            onClick={() => setIsChatting(true)}
                        >
                            <IconSparkles /> <span className="max-md:sr-only">Tanya AI</span>{' '}
                            <Kbd className="max-md:hidden">⌘J</Kbd>
                        </Button>
                    )}
                </div>
            </header>
            <div className="@container/page relative flex min-h-0 flex-1 gap-2">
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
    /** The part that scrolls. */
    ref?: Ref<HTMLDivElement>;
    children: ReactNode;
}

/** A centered column of sections, for pages that are read from top to bottom instead of scanned as one table. */
export function Sections({ isWide = false, ref, children }: SectionsProps) {
    return (
        <div ref={ref} className="min-h-0 flex-1 overflow-y-auto">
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

interface SectionProps {
    /** For a link to the section. */
    id?: string;
    title: string;
    description: string;
    action?: ReactNode;
    children: ReactNode;
}

export function Section({ id, title, description, action, children }: SectionProps) {
    return (
        <section id={id} aria-label={title} className="flex scroll-mt-6 flex-col gap-4">
            <div className="flex items-start gap-2">
                <div className="flex min-w-0 flex-1 flex-col gap-1">
                    <h2 className="font-semibold">{title}</h2>
                    <p className="wrap-anywhere text-muted-foreground">{description}</p>
                </div>
                {action}
            </div>
            {children}
        </section>
    );
}
