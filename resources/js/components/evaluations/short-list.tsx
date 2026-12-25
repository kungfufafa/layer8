import { Children, type ReactNode, useState } from 'react';

import { Button } from '@/components/ui/button';

/** How many rows are shown at first, unless only one or two would be left out. */
const shown = 8;

/** A list in a box that can be long, and then only begins to show itself. */
export function ShortList({ children }: { children: ReactNode }) {
    const [isOpen, setIsOpen] = useState(false);
    const rows = Children.toArray(children);
    const isLong = rows.length > shown + 2;

    return (
        <div className="rounded-md border bg-background">
            <ul className="divide-y">{isLong && !isOpen ? rows.slice(0, shown) : rows}</ul>
            {isLong && (
                <div className="border-t px-1 py-1">
                    <Button variant="ghost" size="sm" aria-expanded={isOpen} onClick={() => setIsOpen(!isOpen)}>
                        {isOpen ? 'Tampilkan sedikit' : `Tampilkan ${rows.length - shown} lainnya`}
                    </Button>
                </div>
            )}
        </div>
    );
}
