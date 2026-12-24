import type { Icon as TablerIcon } from '@tabler/icons-react';
import type { ReactNode } from 'react';

interface Props {
    icon: TablerIcon;
    title: string;
    description: ReactNode;
    children: ReactNode;
}

/** What a row of a card holds: what it is about on the left, and its value or control on the right. */
export function CardRow({ icon: Icon, title, description, children }: Props) {
    return (
        <>
            <span className="flex size-8 shrink-0 items-center justify-center rounded-md border bg-background text-foreground-secondary">
                <Icon className="size-4" />
            </span>
            <div className="min-w-0 flex-1">
                <p className="font-medium text-foreground">{title}</p>
                <div className="text-xs text-muted-foreground">{description}</div>
            </div>
            {children}
        </>
    );
}
