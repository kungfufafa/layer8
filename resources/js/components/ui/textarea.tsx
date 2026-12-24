import * as React from 'react';
import { cn } from 'cn';

function Textarea({ className, ...props }: React.ComponentProps<'textarea'>) {
    return (
        <textarea
            data-slot="textarea"
            className={cn(
                'flex field-sizing-content min-h-20 w-full rounded-lg border border-input bg-accent-lighter px-2 py-1.5 text-base text-foreground transition-colors outline-none placeholder:font-medium placeholder:text-foreground-light focus:border-ring disabled:cursor-not-allowed disabled:text-muted-foreground aria-invalid:border-destructive-border md:text-sm',
                className,
            )}
            {...props}
        />
    );
}

export { Textarea };
