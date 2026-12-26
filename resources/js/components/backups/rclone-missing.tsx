import { useForm, usePoll } from '@inertiajs/react';
import { useEffect } from 'react';

import { SeverityIcon } from '@/components/inventory/problem-list';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { useRole } from '@/hooks/use-role';
import type { RcloneInstallation } from '@/types/backups';

/** Says that no storage can be reached without rclone, and lets an admin install it and follow that. */
export function RcloneMissing({ installation }: { installation: RcloneInstallation | null }) {
    const { isAdmin } = useRole();
    const { post, processing } = useForm({});
    const isQueued = installation?.state === 'queued';
    const isRunning = isQueued || installation?.state === 'running';
    const progress = isQueued
        ? 'Menunggu queue. Pastikan queue:work jalan; halaman ini diperbarui sendiri.'
        : 'Sedang diunduh dan dipasang. Halaman ini diperbarui sendiri setelah selesai.';
    const failure = installation?.state === 'failed' ? installation.failure : null;
    const { start, stop } = usePoll(2000, { only: ['rclone', 'rclone_installation'] }, { autoStart: false });

    useEffect(() => {
        if (isRunning) {
            start();
        }

        return stop;
    }, [isRunning]);

    return (
        <Card>
            <CardContent className="flex flex-wrap items-center gap-x-3 gap-y-2 px-3 py-2.5">
                <SeverityIcon severity="error" />
                <div className="min-w-0 flex-1 basis-60">
                    <p>rclone belum terpasang di server Layer8</p>
                    <p className="text-xs text-muted-foreground">
                        {isRunning
                            ? progress
                            : isAdmin
                              ? 'Tanpa rclone, backup tidak bisa disimpan dan penyimpanan tidak bisa dicek. Layer8 bisa memasangnya sendiri.'
                              : 'Tanpa rclone, backup tidak bisa disimpan. Minta admin memasangnya.'}
                    </p>
                    {failure && (
                        <p role="alert" className="text-xs wrap-anywhere text-destructive">
                            {failure}
                        </p>
                    )}
                </div>
                {isAdmin && (
                    <Button
                        size="sm"
                        disabled={processing || isRunning}
                        onClick={() => post('/rclone-installation', { preserveScroll: true })}
                    >
                        {processing || isRunning ? 'Memasang...' : 'Pasang rclone'}
                    </Button>
                )}
            </CardContent>
        </Card>
    );
}
