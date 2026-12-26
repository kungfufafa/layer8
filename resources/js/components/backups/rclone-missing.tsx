import { useForm } from '@inertiajs/react';

import { SeverityIcon } from '@/components/inventory/problem-list';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import { useRole } from '@/hooks/use-role';

/** Says that no storage can be reached without rclone, and lets an admin install it. */
export function RcloneMissing() {
    const { isAdmin } = useRole();
    const { post, processing, errors } = useForm({});
    const failure = (errors as Partial<Record<string, string>>).rclone;

    return (
        <Card>
            <CardContent className="flex flex-wrap items-center gap-x-3 gap-y-2 px-3 py-2.5">
                <SeverityIcon severity="error" />
                <div className="min-w-0 flex-1 basis-60">
                    <p>rclone belum terpasang di server Layer8</p>
                    <p className="text-xs text-muted-foreground">
                        {isAdmin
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
                        disabled={processing}
                        onClick={() => post('/rclone-installation', { preserveScroll: true })}
                    >
                        {processing ? 'Memasang...' : 'Pasang rclone'}
                    </Button>
                )}
            </CardContent>
        </Card>
    );
}
