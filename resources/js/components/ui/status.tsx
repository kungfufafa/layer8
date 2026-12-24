import type { ComponentProps } from 'react';
import { cn } from 'cn';

const colors = {
    green: 'bg-tag-green text-tag-green-foreground',
    red: 'bg-tag-red text-tag-red-foreground',
    orange: 'bg-tag-orange text-tag-orange-foreground',
    gray: 'bg-tag-gray text-tag-gray-foreground',
};

function Status({ color, className, ...props }: ComponentProps<'span'> & { color: keyof typeof colors }) {
    return (
        <span
            data-slot="status"
            className={cn(
                'inline-flex h-5 shrink-0 items-center gap-1 rounded-full px-2 text-sm whitespace-nowrap corner-round before:size-1 before:rounded-full before:bg-current before:corner-round',
                colors[color],
                className,
            )}
            {...props}
        />
    );
}

export { Status };
