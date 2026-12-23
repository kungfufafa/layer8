import { IconAlertTriangle, IconCircleCheck } from '@tabler/icons-react';
import { useState } from 'react';

import { ApplyDifference } from '@/components/inventory/apply-difference';
import { EntityChip } from '@/components/inventory/entity-chip';
import { SeverityIcon } from '@/components/inventory/problem-list';
import { Empty, Page, Toolbar } from '@/components/page';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { useScope } from '@/hooks/use-scope';
import { entities } from '@/lib/entities';
import { severities } from '@/lib/inventory';
import { describeProblem } from '@/lib/problems';
import type { Problem, Severity } from '@/types/inventory';

export default function Index({ problems }: { problems: Problem[] }) {
    const { scope, includes } = useScope();
    const [shown, setShown] = useState<Severity | 'all'>('all');

    const inScope = problems.filter(({ entity }) => includes(entity));
    const rows = inScope.filter(({ severity }) => shown === 'all' || severity === shown);
    const count = (severity: Severity) => inScope.filter((problem) => problem.severity === severity).length;

    return (
        <Page icon={IconAlertTriangle} title="Masalah">
            <Toolbar label={scope ? scope.label : 'Semua'} count={rows.length}>
                <Tabs value={shown} onValueChange={(value) => setShown(value as Severity | 'all')} className="ml-auto">
                    <TabsList>
                        <TabsTrigger value="all">Semua</TabsTrigger>
                        {(Object.keys(severities) as Severity[]).map((severity) => (
                            <TabsTrigger key={severity} value={severity}>
                                {severities[severity].label}
                                <span className="text-foreground-light">{count(severity)}</span>
                            </TabsTrigger>
                        ))}
                    </TabsList>
                </Tabs>
            </Toolbar>

            <div className="min-h-0 flex-1 overflow-y-auto pl-3">
                {rows.length > 0 ? (
                    <Table className="border-t border-border-light">
                        <TableHeader>
                            <TableRow>
                                <TableHead>Masalah</TableHead>
                                <TableHead>Di</TableHead>
                                <TableHead>Jenis</TableHead>
                            </TableRow>
                        </TableHeader>
                        <TableBody>
                            {rows.map((problem, index) => {
                                const { title, hint } = describeProblem(problem);

                                return (
                                    <TableRow key={index}>
                                        <TableCell className="min-w-72 whitespace-normal">
                                            <div className="flex gap-2 py-1.5">
                                                <span className="pt-0.5">
                                                    <SeverityIcon severity={problem.severity} />
                                                </span>
                                                <div className="min-w-0">
                                                    <p className="wrap-anywhere">{title}</p>
                                                    <p className="text-xs text-muted-foreground">{hint}</p>
                                                </div>
                                                <ApplyDifference problem={problem} className="ml-auto" />
                                            </div>
                                        </TableCell>
                                        <TableCell className="max-w-64">
                                            <EntityChip entity={problem.entity} />
                                        </TableCell>
                                        <TableCell className="text-muted-foreground">
                                            {entities[problem.entity.entity_type].label}
                                        </TableCell>
                                    </TableRow>
                                );
                            })}
                        </TableBody>
                    </Table>
                ) : (
                    <Empty>
                        <IconCircleCheck className="size-6 text-tag-green-foreground" />
                        <p>Tidak ada masalah di sini.</p>
                    </Empty>
                )}
            </div>
        </Page>
    );
}
