import type { ReactNode } from 'react';

export function Row({ label, children }: { label: ReactNode; children: ReactNode }) {
    return (
        <div className="flex min-h-6 gap-2">
            <dt className="flex h-6 w-40 shrink-0 items-center gap-1 text-xs text-muted-foreground">{label}</dt>
            <dd className="flex min-w-0 flex-1 flex-wrap items-center gap-1 wrap-anywhere">{children || '-'}</dd>
        </div>
    );
}

export function Facts({ title, children }: { title: string; children: ReactNode }) {
    return (
        <section className="flex flex-col gap-1.5">
            <h3 className="font-medium">{title}</h3>
            <dl className="flex flex-col gap-1">{children}</dl>
        </section>
    );
}
