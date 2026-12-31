import type { Icon as TablerIcon } from '@tabler/icons-react';
import { cn } from 'cn';
import type { ReactNode } from 'react';

import { type Hue, hues } from '@/lib/sections';

/** An icon on a quiet square. A hue tints only the icon, so that a list of them stays calm. */
export function IconBox({ icon: Icon, hue, children }: { icon?: TablerIcon; hue?: Hue; children?: ReactNode }) {
    return (
        <span className="flex size-6 shrink-0 items-center justify-center rounded-md bg-accent text-foreground-secondary">
            {children ?? (Icon && <Icon className={cn('size-4', hue && hues[hue].text)} />)}
        </span>
    );
}
