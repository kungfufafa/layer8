import { Link } from '@inertiajs/react';

import { SeverityIcon } from '@/components/inventory/problem-list';
import { Button } from '@/components/ui/button';
import { describeStorageProblem } from '@/lib/problems';
import type { StorageProblem } from '@/types/inventory';

/** Places for backups that can't be reached or are nearly full, apart from the items of the inventory. */
export function StorageProblems({ problems }: { problems: StorageProblem[] }) {
    return (
        <ul aria-label="Penyimpanan" className="divide-y">
            {problems.map((problem) => {
                const { title, hint } = describeStorageProblem(problem);

                return (
                    <li key={`${problem.code}:${problem.backup_destination_id}`} className="flex gap-2 px-3 py-2.5">
                        <span className="pt-0.5">
                            <SeverityIcon severity={problem.severity} />
                        </span>
                        <div className="min-w-0">
                            <p className="wrap-anywhere">{title}</p>
                            <p className="text-xs wrap-anywhere text-muted-foreground">{hint}</p>
                        </div>
                        <Button
                            variant="outline"
                            size="sm"
                            className="ml-auto shrink-0"
                            nativeButton={false}
                            render={<Link href="/backups" />}
                        >
                            Buka Backup
                        </Button>
                    </li>
                );
            })}
        </ul>
    );
}
