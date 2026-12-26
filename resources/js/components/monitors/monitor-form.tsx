import { useForm } from '@inertiajs/react';
import type { SubmitEvent } from 'react';

import { FormField } from '@/components/form-field';
import { Button } from '@/components/ui/button';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { useRole } from '@/hooks/use-role';
import { subjectOf } from '@/lib/monitors';
import type { WatchedMonitor } from '@/types/monitors';

interface Props {
    /** The monitor to change, or nothing to add an address. */
    monitor?: WatchedMonitor;
    onClose: () => void;
}

export function MonitorForm({ monitor, onClose }: Props) {
    const entity = monitor?.entity;
    const { seesEveryClient } = useRole();
    const { data, setData, post, put, processing, errors } = useForm({
        name: entity ? '' : (monitor?.name ?? ''),
        address: monitor?.address ?? '',
    });

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        const options = { preserveScroll: true, onSuccess: onClose };

        if (monitor) {
            put(`/monitors/${monitor.id}`, options);
        } else {
            post('/monitors', options);
        }
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false}>
                <DialogHeader>
                    <DialogTitle>{monitor ? `Ubah ${monitor.name}` : 'Pantau alamat lain'}</DialogTitle>
                    <DialogDescription>
                        {monitor
                            ? 'Kalau alamatnya diganti, riwayatnya mulai dari awal.'
                            : seesEveryClient
                              ? 'Untuk yang tidak ada di inventaris. Subdomain sudah dipantau otomatis.'
                              : 'Alamat lain di salah satu subdomain Anda, misalnya halaman health-nya.'}
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex flex-col gap-4">
                    {!entity && (
                        <FormField id="name" label="Nama" error={errors.name}>
                            <Input
                                id="name"
                                autoComplete="off"
                                placeholder="Database kantor"
                                value={data.name}
                                aria-invalid={Boolean(errors.name)}
                                onChange={(event) => setData('name', event.target.value)}
                            />
                        </FormField>
                    )}
                    <FormField
                        id="address"
                        label="Alamat"
                        hint={
                            entity
                                ? `Kosongkan untuk mengecek seperti biasa: ${subjectOf({ ...monitor!, address: null })}.`
                                : 'Alamat web, atau host dan port untuk yang bukan web.'
                        }
                        error={errors.address}
                    >
                        <Input
                            id="address"
                            autoComplete="off"
                            spellCheck={false}
                            placeholder={entity ? 'https://app.example.com/health' : 'https://… atau 192.0.2.10:5432'}
                            value={data.address}
                            aria-invalid={Boolean(errors.address)}
                            onChange={(event) => setData('address', event.target.value)}
                        />
                    </FormField>
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing}>
                            {monitor ? 'Simpan' : 'Pantau'}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
