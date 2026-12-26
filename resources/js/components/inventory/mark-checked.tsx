import { router } from '@inertiajs/react';
import { IconChecks } from '@tabler/icons-react';
import { toast } from 'sonner';

import { Button } from '@/components/ui/button';
import type { EntityKey } from '@/types/inventory';

interface Props {
    items?: EntityKey[];
    relations?: number[];
    label?: string;
    iconLabel?: string;
    onChecked?: () => void;
}

/** Records that someone made sure that items, or links between them, are still recorded right. */
export function MarkChecked({ items = [], relations = [], label = 'Sudah dicek', iconLabel, onChecked }: Props) {
    const check = () =>
        router.post(
            '/verifications',
            { items: items.map(({ entity_type, id }) => ({ entity_type, id })), relations },
            {
                preserveScroll: true,
                onSuccess: onChecked,
                onError: (errors) => toast.error(Object.values(errors).join(' ')),
            },
        );

    return iconLabel ? (
        <Button variant="ghost" size="icon-sm" aria-label={iconLabel} title={iconLabel} onClick={check}>
            <IconChecks />
        </Button>
    ) : (
        <Button variant="outline" size="sm" onClick={check}>
            <IconChecks /> {label}
        </Button>
    );
}
