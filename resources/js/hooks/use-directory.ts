import { usePage } from '@inertiajs/react';

import { keyOf } from '@/lib/inventory';
import type { EntityKey, Listing } from '@/types/inventory';

const noListings: Listing[] = [];
const indexes = new WeakMap<Listing[], Map<string, Listing>>();

function indexOf(listings: Listing[]) {
    let index = indexes.get(listings);

    if (!index) {
        index = new Map(listings.map((listing) => [keyOf(listing), listing]));
        indexes.set(listings, index);
    }

    return index;
}

/** Every item in the inventory by name, for pickers, search, and links. */
export function useDirectory() {
    const listings = usePage().props.directory ?? noListings;

    return { listings, find: (key: EntityKey) => indexOf(listings).get(keyOf(key)) };
}
