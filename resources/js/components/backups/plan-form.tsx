import { useForm } from '@inertiajs/react';
import type { SubmitEvent } from 'react';

import { ScheduleFields } from '@/components/backups/schedule-fields';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { ARCHIVE_TRY_OUT } from '@/lib/backups';
import type { Destination, Plan, Schedule } from '@/types/backups';

interface Props {
    plan: Plan;
    destinations: Destination[];
    onClose: () => void;
}

export function PlanForm({ plan, destinations, onClose }: Props) {
    const { data, setData, errors, processing, put } = useForm<Schedule>({
        backup_destination_id: plan.backup_destination_id,
        copy_destination_id: plan.copy_destination_id,
        frequency: plan.frequency,
        hour: plan.hour,
        timezone: plan.timezone,
        keep_days: plan.keep_days,
        tests_restores: plan.tests_restores,
    });

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        put(`/backup-plans/${plan.id}`, { preserveScroll: true, onSuccess: onClose });
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false}>
                <DialogHeader>
                    <DialogTitle>Ubah jadwal {plan.name}</DialogTitle>
                    <DialogDescription>
                        Backup yang sudah ada tetap di tempatnya, walaupun penyimpanannya diganti.
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex flex-col gap-4">
                    <ScheduleFields
                        schedule={data}
                        destinations={destinations}
                        errors={errors}
                        tryOut={plan.source.kind === 'database' ? undefined : ARCHIVE_TRY_OUT}
                        onChange={(changes) => setData((current) => ({ ...current, ...changes }))}
                    />
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing}>
                            Simpan
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
