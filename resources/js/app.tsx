import '../css/app.css';
import { createInertiaApp, router } from '@inertiajs/react';
import { ThemeProvider } from 'next-themes';

import { Toaster } from '@/components/ui/sonner';
import { TooltipProvider } from '@/components/ui/tooltip';

void createInertiaApp({
    serverHead: true,
    progress: {
        color: '#F53003',
    },
    withApp: (app) => (
        // The inline script in app.html sets the initial theme, so the provider's own script is left inert.
        <ThemeProvider attribute="class" scriptProps={{ type: 'application/json' }}>
            <TooltipProvider>{app}</TooltipProvider>
            <Toaster />
        </ThemeProvider>
    ),
});

if (import.meta.env.DEV && typeof document !== 'undefined') {
    document.addEventListener('laravel:restarted', (event) => {
        event.preventDefault();
        router.reload();
    });
}
