import { router } from '@inertiajs/react';

/** Both Inertia history and the browser's back/forward cache can outlive a storage grant. */
export function refreshRestoredStorages() {
    const stop = router.on('navigate', ({ detail }) => {
        if (detail.type === 'history' && detail.page.component === 'Storages/Index') {
            router.reload();
        }
    });

    function onPageShow(event: PageTransitionEvent) {
        if (event.persisted && window.location.pathname === '/backup-destinations') {
            router.reload();
        }
    }

    window.addEventListener('pageshow', onPageShow);

    return () => {
        stop();
        window.removeEventListener('pageshow', onPageShow);
    };
}
