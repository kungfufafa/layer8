import '../css/app.css';
import { createInertiaApp, router } from '@inertiajs/react';
import { ThemeProvider } from 'next-themes';
import { toast } from 'sonner';

import { Toaster } from '@/components/ui/sonner';
import { TooltipProvider } from '@/components/ui/tooltip';
import { AppLayout } from '@/layouts/app-layout';
import { savedToast } from '@/lib/proposals';
import { refreshRestoredStorages } from '@/lib/storage-history';

const pagesWithoutLayout = ['Login', 'TwoFactorChallenge', 'PasswordReset/Edit', 'Setup', 'Error'];

void createInertiaApp({
    serverHead: true,
    progress: {
        color: 'var(--primary)',
    },
    layout: (name) => (pagesWithoutLayout.includes(name) ? undefined : AppLayout),
    withApp: (app) => (
        // The inline script in app.html sets the initial theme, so the provider's own script is left inert.
        <ThemeProvider attribute="class" scriptProps={{ type: 'application/json' }}>
            <TooltipProvider>{app}</TooltipProvider>
            <Toaster />
        </ThemeProvider>
    ),
});

function undo(change: number) {
    router.post(
        `/changes/${change}/restoration`,
        {},
        {
            preserveScroll: true,
            onError: (errors) => toast.error(Object.values(errors).join(' ')),
        },
    );
}

if (typeof document !== 'undefined') {
    refreshRestoredStorages();

    router.on('flash', ({ detail: { flash } }) => {
        if (flash.toast) {
            const { message, undo: change } = flash.toast;

            toast.success(message, {
                id: change ? undefined : savedToast,
                action: change ? { label: 'Urungkan', onClick: () => undo(change) } : undefined,
                duration: change ? 10_000 : undefined,
            });
        }
    });
}

if (import.meta.env.DEV && typeof document !== 'undefined') {
    document.addEventListener('laravel:restarted', (event) => {
        event.preventDefault();
        router.reload();
    });
}
