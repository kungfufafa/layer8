import { useTheme } from 'next-themes';
import { Toaster as Sonner, type ToasterProps } from 'sonner';
import { IconCircleCheck, IconInfoCircle, IconAlertTriangle, IconAlertOctagon, IconLoader } from '@tabler/icons-react';

const Toaster = ({ ...props }: ToasterProps) => {
    const { theme = 'system' } = useTheme();

    return (
        <Sonner
            theme={theme as ToasterProps['theme']}
            className="toaster group"
            position="bottom-center"
            offset={12}
            mobileOffset={{ bottom: 52 }}
            icons={{
                success: <IconCircleCheck className="size-4" />,
                info: <IconInfoCircle className="size-4" />,
                warning: <IconAlertTriangle className="size-4" />,
                error: <IconAlertOctagon className="size-4" />,
                loading: <IconLoader className="size-4 animate-spin" />,
            }}
            style={
                {
                    '--normal-bg': 'var(--background)',
                    '--normal-text': 'var(--foreground)',
                    '--normal-border': 'transparent',
                    '--border-radius': 'var(--radius)',
                    '--width': '296px',
                } as React.CSSProperties
            }
            toastOptions={{
                classNames: {
                    toast: 'cn-toast p-2! gap-2! [&_[data-icon]]:m-0! font-sans! text-sm! shadow-md!',
                    title: 'font-medium!',
                    description: 'text-xs! text-muted-foreground!',
                    success: '[&_[data-icon]]:text-tag-green-foreground',
                    info: '[&_[data-icon]]:text-primary',
                    warning: '[&_[data-icon]]:text-tag-orange-foreground',
                    error: '[&_[data-icon]]:text-destructive',
                },
            }}
            {...props}
        />
    );
};

export { Toaster };
