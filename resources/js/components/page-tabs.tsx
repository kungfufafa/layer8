import { Link, usePage } from '@inertiajs/react';
import { cn } from 'cn';
import { useEffect, useRef } from 'react';

import { type MenuItem, pathOf } from '@/lib/navigation';

/** The pages under one menu item, as tabs. */
export function PageTabs({ item: { label, pages }, className }: { item: MenuItem; className?: string }) {
    const path = pathOf(usePage().url);
    const active = useRef<HTMLAnchorElement>(null);

    useEffect(() => {
        active.current?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    }, []);

    return (
        <nav aria-label={label} className={cn('flex items-center gap-0.5 overflow-x-auto no-scrollbar', className)}>
            {pages.map(({ label, href }) => (
                <Link
                    key={href}
                    ref={href === path ? active : undefined}
                    href={href}
                    aria-current={href === path ? 'page' : undefined}
                    className="flex h-7 shrink-0 items-center rounded-md px-2 text-sm font-medium text-foreground-secondary hover:bg-accent focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring aria-[current]:bg-accent-medium aria-[current]:text-foreground"
                >
                    {label}
                </Link>
            ))}
        </nav>
    );
}
