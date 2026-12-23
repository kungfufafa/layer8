import { Button as ButtonPrimitive } from '@base-ui/react/button';
import { cva, type VariantProps } from 'class-variance-authority';
import { cn } from 'cn';

const buttonVariants = cva(
    "group/button inline-flex shrink-0 items-center justify-center gap-1 rounded-lg border bg-clip-padding px-2 text-sm font-medium whitespace-nowrap transition-colors duration-100 select-none focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-ring disabled:pointer-events-none disabled:opacity-50 aria-invalid:border-destructive-border [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4",
    {
        variants: {
            variant: {
                default:
                    'border-accent bg-primary text-primary-foreground hover:bg-primary-hover active:bg-primary-active',
                outline:
                    'border-accent-medium bg-accent-lighter text-foreground-secondary hover:bg-background-tertiary active:bg-background-quaternary aria-expanded:bg-background-tertiary',
                secondary:
                    'border-transparent bg-secondary text-secondary-foreground hover:bg-accent-medium active:bg-accent-strong aria-expanded:bg-accent-medium',
                ghost: 'border-transparent text-foreground-secondary hover:bg-accent active:bg-accent-medium aria-expanded:bg-accent',
                destructive:
                    'border-accent bg-destructive text-primary-foreground hover:bg-destructive-hover active:bg-destructive-active',
                link: 'h-auto border-0 px-1 text-xs text-foreground-light hover:text-muted-foreground',
            },
            size: {
                default: 'h-8',
                xs: "h-5 px-1 text-xs [&_svg:not([class*='size-'])]:size-3",
                sm: "h-6 [&_svg:not([class*='size-'])]:size-3.5",
                lg: 'h-10 px-3',
                icon: 'size-8 px-0',
                'icon-xs': "size-5 px-0 [&_svg:not([class*='size-'])]:size-3",
                'icon-sm': 'size-6 px-0',
                'icon-lg': 'size-10 px-0',
            },
        },
        compoundVariants: [{ variant: 'link', className: 'h-auto' }],
        defaultVariants: {
            variant: 'default',
            size: 'default',
        },
    },
);

function Button({
    className,
    variant = 'default',
    size = 'default',
    ...props
}: ButtonPrimitive.Props & VariantProps<typeof buttonVariants>) {
    return (
        <ButtonPrimitive data-slot="button" className={cn(buttonVariants({ variant, size, className }))} {...props} />
    );
}

export { Button, buttonVariants };
