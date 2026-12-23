import type { Icon as TablerIcon } from '@tabler/icons-react';

export function IconBox({ icon: Icon }: { icon: TablerIcon }) {
    return (
        <span className="flex size-6 shrink-0 items-center justify-center rounded-md bg-accent text-foreground-secondary">
            <Icon className="size-4" />
        </span>
    );
}
