import { mergeProps } from '@base-ui/react/merge-props';
import { useRender } from '@base-ui/react/use-render';
import { cva, type VariantProps } from 'class-variance-authority';
import { cn } from 'cn';

const badgeVariants = cva(
    'group/badge inline-flex h-5 w-fit max-w-full shrink-0 items-center gap-1 overflow-hidden rounded-[4px] align-middle corner-round px-2 text-sm font-normal whitespace-nowrap focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-ring [&>svg]:pointer-events-none [&>svg]:size-3.5 [&>svg]:shrink-0',
    {
        variants: {
            variant: {
                default: 'bg-primary text-primary-foreground',
                secondary: 'bg-secondary px-1 text-foreground',
                destructive: 'bg-destructive-subtle text-tag-red-foreground',
                outline: 'rounded-full border border-border-strong bg-accent-lighter text-foreground',
                ghost: 'px-1 text-foreground hover:bg-accent',
                link: 'px-1 text-foreground-light hover:text-muted-foreground',
                gray: 'bg-tag-gray text-tag-gray-foreground',
                red: 'bg-tag-red text-tag-red-foreground',
                orange: 'bg-tag-orange text-tag-orange-foreground',
                yellow: 'bg-tag-yellow text-tag-yellow-foreground',
                green: 'bg-tag-green text-tag-green-foreground',
                turquoise: 'bg-tag-turquoise text-tag-turquoise-foreground',
                sky: 'bg-tag-sky text-tag-sky-foreground',
                blue: 'bg-tag-blue text-tag-blue-foreground',
                purple: 'bg-tag-purple text-tag-purple-foreground',
                pink: 'bg-tag-pink text-tag-pink-foreground',
            },
        },
        defaultVariants: {
            variant: 'gray',
        },
    },
);

function Badge({
    className,
    variant = 'gray',
    render,
    ...props
}: useRender.ComponentProps<'span'> & VariantProps<typeof badgeVariants>) {
    return useRender({
        defaultTagName: 'span',
        props: mergeProps<'span'>(
            {
                className: cn(badgeVariants({ variant }), className),
            },
            props,
        ),
        render,
        state: {
            slot: 'badge',
            variant,
        },
    });
}

export { Badge, badgeVariants };
