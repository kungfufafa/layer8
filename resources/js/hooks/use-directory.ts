import { usePage } from '@inertiajs/react';

import { keyOf } from '@/lib/inventory';
import type { EntityKey, Listing } from '@/types/inventory';

const noListings: Listing[] = [];
const finders = new WeakMap<Listing[], (key: EntityKey) => Listing | undefined>();

/** The same function for the same listings, so that what is worked out from it can be kept. */
function finderOf(listings: Listing[]) {
    let find = finders.get(listings);

    if (!find) {
        const index = new Map(listings.map((listing) => [keyOf(listing), listing]));
        find = (key) => index.get(keyOf(key));
        finders.set(listings, find);
    }

    return find;
}

/** Whether anything is recorded, apart from the environments that every installation starts with. */
export const hasRecords = (listings: Listing[]) => listings.some(({ entity_type }) => entity_type !== 'environment');

/** Every item in the inventory by name, for pickers, search, and links. */
export function useDirectory() {
    const listings = usePage().props.directory ?? noListings;

    return { listings, find: finderOf(listings) };
}
