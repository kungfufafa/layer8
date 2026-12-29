import { Link } from '@inertiajs/react';
import { IconPlus, IconRoute, IconTemplate } from '@tabler/icons-react';

import { Button } from '@/components/ui/button';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuGroup,
    DropdownMenuItem,
    DropdownMenuLabel,
    DropdownMenuSeparator,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useRole } from '@/hooks/use-role';
import { addLinkOf, connectLinks, type PageLink } from '@/lib/navigation';

const automatic: PageLink[] = [connectLinks.account, connectLinks.server];

const manual: PageLink[] = [
    { label: 'Tambah jalur', href: '/paths/create', icon: IconRoute },
    ...(['domain', 'subdomain'] as const).map(addLinkOf),
    { label: 'Aplikasi dari template', href: '/templates', icon: IconTemplate },
    ...(['subscription', 'client', 'project'] as const).map(addLinkOf),
];

const renderLink = ({ label, href, icon: Icon }: PageLink) => (
    <DropdownMenuItem key={href} render={<Link href={href} />}>
        <Icon /> {label}
    </DropdownMenuItem>
);

/** The things that people add most, by whether they fill in by themselves. */
export function AddMenu() {
    const { isAdmin } = useRole();

    return (
        <DropdownMenu>
            <DropdownMenuTrigger render={<Button size="sm" />}>
                <IconPlus /> Tambah
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="w-60">
                {isAdmin && (
                    <>
                        <DropdownMenuGroup>
                            <DropdownMenuLabel>Terisi sendiri</DropdownMenuLabel>
                            {automatic.map(renderLink)}
                        </DropdownMenuGroup>
                        <DropdownMenuSeparator />
                    </>
                )}
                <DropdownMenuGroup>
                    <DropdownMenuLabel>Dicatat sendiri</DropdownMenuLabel>
                    {manual.map(renderLink)}
                </DropdownMenuGroup>
            </DropdownMenuContent>
        </DropdownMenu>
    );
}
