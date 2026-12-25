import { usePage } from '@inertiajs/react';
import { useState } from 'react';

import { pages, queryOf } from '@/lib/navigation';

/** The page that someone came from to settle one thing, for as long as this page stays open. */
export function useBackLink() {
    const { url } = usePage();
    const [back] = useState(() => pages.find(({ href }) => href === queryOf(url).get('back')));

    return back;
}
