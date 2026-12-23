import {
    IconActivity,
    IconClock,
    IconCopy,
    IconInfoCircle,
    IconRoute,
    IconServer,
    IconUsers,
    IconWorld,
    type Icon as TablerIcon,
} from '@tabler/icons-react';
import type { ReactNode } from 'react';
import { toast } from 'sonner';

import { SidePanel } from '@/components/side-panel';
import { HopPath } from '@/components/subdomains/hop-path';
import { environments, statuses } from '@/components/subdomains/meta';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import type { Subdomain } from '@/types/subdomain';

async function copy(text: string, message: string) {
    try {
        await navigator.clipboard.writeText(text);
        toast.success(message);
    } catch {
        toast.error('Browser menolak akses clipboard');
    }
}

function Field({ icon: Icon, label, children }: { icon: TablerIcon; label: string; children: ReactNode }) {
    return (
        <div className="flex min-h-6 items-center gap-2">
            <dt className="flex w-32 shrink-0 items-center gap-1 text-xs text-muted-foreground">
                <Icon className="size-4" />
                {label}
            </dt>
            <dd className="min-w-0 truncate">{children}</dd>
        </div>
    );
}

export function SubdomainPanel({ subdomain, onClose }: { subdomain: Subdomain; onClose: () => void }) {
    const status = statuses[subdomain.status];
    const environment = environments[subdomain.environment];
    const path = [subdomain.name, ...subdomain.hops.map((hop) => hop.name)].join(' → ');

    return (
        <SidePanel
            label={`Detail ${subdomain.name}`}
            onClose={onClose}
            header={
                <>
                    <IconWorld className="size-4 shrink-0 text-foreground-secondary" />
                    <h2 className="truncate text-sm font-medium">{subdomain.name}</h2>
                    <span className="shrink-0 text-xs text-foreground-light">
                        Dicek {subdomain.checked_minutes_ago} menit lalu
                    </span>
                </>
            }
        >
            <Tabs defaultValue="path" className="min-h-0 flex-1 gap-0">
                <TabsList variant="line" className="shrink-0 px-2">
                    <TabsTrigger value="path">
                        <IconRoute /> Jalur
                    </TabsTrigger>
                    <TabsTrigger value="details">
                        <IconInfoCircle /> Detail
                    </TabsTrigger>
                </TabsList>
                <TabsContent value="path" className="overflow-y-auto p-3">
                    <HopPath hops={subdomain.hops} />
                </TabsContent>
                <TabsContent value="details" className="overflow-y-auto p-3">
                    <dl className="flex flex-col gap-1">
                        <Field icon={IconActivity} label="Status">
                            <Badge variant={status.color}>{status.label}</Badge>
                        </Field>
                        <Field icon={IconServer} label="Environment">
                            <Badge variant={environment.color}>{environment.label}</Badge>
                        </Field>
                        <Field icon={IconUsers} label="Pemilik">
                            {subdomain.owner}
                        </Field>
                        <Field icon={IconRoute} label="Jumlah hop">
                            {subdomain.hops.length}
                        </Field>
                        <Field icon={IconClock} label="Terakhir dicek">
                            {subdomain.checked_minutes_ago} menit lalu
                        </Field>
                    </dl>
                </TabsContent>
            </Tabs>
            <div className="flex shrink-0 justify-end gap-2 border-t border-border-light bg-background-secondary p-2">
                <Button variant="outline" size="sm" onClick={() => void copy(path, 'Jalur disalin')}>
                    Salin jalur
                </Button>
                <Button size="sm" onClick={() => void copy(subdomain.name, 'Domain disalin')}>
                    <IconCopy /> Salin domain
                </Button>
            </div>
        </SidePanel>
    );
}
