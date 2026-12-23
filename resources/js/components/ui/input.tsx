import * as React from 'react';
import { Input as InputPrimitive } from '@base-ui/react/input';
import { cn } from 'cn';

function Input({ className, type, ...props }: React.ComponentProps<'input'>) {
    return (
        <InputPrimitive
            type={type}
            data-slot="input"
            className={cn(
                'h-8 w-full min-w-0 rounded-lg border border-input bg-accent-lighter px-2 text-base text-foreground transition-colors outline-none file:inline-flex file:h-6 file:border-0 file:bg-transparent file:text-sm file:font-medium file:text-foreground placeholder:font-medium placeholder:text-foreground-light focus:border-ring disabled:cursor-not-allowed disabled:text-muted-foreground aria-invalid:border-destructive-border md:text-sm',
                className,
            )}
            {...props}
        />
    );
}

export { Input };
