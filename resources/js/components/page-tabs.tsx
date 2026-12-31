import { Link, usePage } from '@inertiajs/react';
import { cn } from 'cn';
import { useEffect, useRef } from 'react';

import { useRole } from '@/hooks/use-role';
import { type MenuItem, pathOf } from '@/lib/navigation';
import { hues } from '@/lib/sections';

/** The pages under one menu item, as tabs. */
export function PageTabs({ item: { label, pages, hue }, className }: { item: MenuItem; className?: string }) {
    const path = pathOf(usePage().url);
    const active = useRef<HTMLAnchorElement>(null);
    const { seesEveryClient } = useRole();

    useEffect(() => {
        active.current?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    }, []);

    return (
        <nav aria-label={label} className={cn('flex items-center gap-0.5 overflow-x-auto no-scrollbar', className)}>
            {pages
                .filter((page) => seesEveryClient || !page.isForEveryClient)
                .map(({ label, href }) => (
                    <Link
                        key={href}
                        ref={href === path ? active : undefined}
                        href={href}
                        aria-current={href === path ? 'page' : undefined}
                        className={cn(
                            'flex h-7 shrink-0 items-center rounded-md px-2 text-sm font-medium text-foreground-secondary hover:bg-accent focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring',
                            hue ? hues[hue].current : 'aria-[current]:bg-accent-medium aria-[current]:text-foreground',
                        )}
                    >
                        {label}
                    </Link>
                ))}
        </nav>
    );
}
