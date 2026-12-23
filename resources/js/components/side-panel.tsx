import { IconX } from '@tabler/icons-react';
import type { ReactNode } from 'react';

import { Button } from '@/components/ui/button';

interface Props {
    label: string;
    header: ReactNode;
    onClose: () => void;
    children: ReactNode;
}

export function SidePanel({ label, header, onClose, children }: Props) {
    return (
        <aside
            aria-label={label}
            className="flex w-[500px] max-w-[45%] shrink-0 flex-col overflow-hidden rounded-lg border bg-background max-md:absolute max-md:inset-0 max-md:z-10 max-md:w-auto max-md:max-w-none"
        >
            <div className="flex h-10 shrink-0 items-center gap-2 border-b border-border-light px-2">
                <Button variant="ghost" size="icon-sm" aria-label="Tutup panel" onClick={onClose}>
                    <IconX />
                </Button>
                {header}
            </div>
            {children}
        </aside>
    );
}
