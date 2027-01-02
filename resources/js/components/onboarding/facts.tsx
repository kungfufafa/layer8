import { IconHome, IconSearch, IconSitemap, type Icon as TablerIcon } from '@tabler/icons-react';
import type { ReactNode } from 'react';

import { CardRow } from '@/components/card-row';
import { Card, CardContent } from '@/components/ui/card';

export interface Fact {
    icon: TablerIcon;
    title: string;
    description: ReactNode;
    action?: ReactNode;
}

/** Things to know or to choose from, one per row. */
export function Facts({ facts, label }: { facts: Fact[]; label: string }) {
    return (
        <Card>
            <CardContent className="p-0">
                <ul aria-label={label} className="divide-y">
                    {facts.map(({ icon, title, description, action }) => (
                        <li key={title} className="flex items-center gap-3 px-3 py-2.5">
                            <CardRow icon={icon} title={title} description={description}>
                                {action}
                            </CardRow>
                        </li>
                    ))}
                </ul>
            </CardContent>
        </Card>
    );
}

/** Where everyone finds what they came for, once this is over. */
export const places: Fact[] = [
    { icon: IconHome, title: 'Beranda', description: 'Apa yang perlu dibereskan, dan apa yang segera habis.' },
    { icon: IconSitemap, title: 'Topologi', description: 'Peta dari alamat web sampai ke server dan databasenya.' },
    { icon: IconSearch, title: 'Cari', description: 'Tekan ⌘K atau Ctrl+K di halaman mana pun, lalu ketik namanya.' },
];
