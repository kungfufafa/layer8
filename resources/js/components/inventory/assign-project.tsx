import { router } from '@inertiajs/react';
import { IconFolder } from '@tabler/icons-react';
import { toast } from 'sonner';

import { PickerPopover } from '@/components/inventory/entity-picker';
import { Button } from '@/components/ui/button';
import type { EntityKey } from '@/types/inventory';

export function AssignProject({ items, onAssigned }: { items: EntityKey[]; onAssigned: () => void }) {
    const assign = (project: EntityKey) =>
        router.post(
            '/project-assignments',
            { project_id: project.id, entities: items.map(({ entity_type, id }) => ({ entity_type, id })) },
            {
                preserveScroll: true,
                onSuccess: onAssigned,
                onError: (errors) => toast.error(Object.values(errors).join(' ')),
            },
        );

    return (
        <PickerPopover
            types={['project']}
            selected={[]}
            onPick={assign}
            trigger={<Button variant="outline" size="sm" />}
        >
            <IconFolder /> Atur project
        </PickerPopover>
    );
}
