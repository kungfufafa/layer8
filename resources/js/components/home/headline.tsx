import { Link } from '@inertiajs/react';
import { IconX } from '@tabler/icons-react';
import { Fragment, useRef } from 'react';

import { EntityIcon } from '@/components/inventory/entity-icon';
import { Button } from '@/components/ui/button';
import { useDirectory } from '@/hooks/use-directory';
import { useScope } from '@/hooks/use-scope';
import { entities } from '@/lib/entities';
import { clientsOf, countsOf, headlineOf } from '@/lib/overview';
import type { AdminProblem, EntityType, Problem } from '@/types/inventory';

/** The kinds that tell how big the inventory is, in the order that they are counted. */
const counted: EntityType[] = [
    'client',
    'project',
    'domain',
    'subdomain',
    'dns_record',
    'ip',
    'compute_node',
    'app',
    'data_resource',
    'subscription',
];

/** “DNS record” stays as it is, and “Klien” becomes “klien”, as it is said after a number. */
const nounOf = (type: EntityType) =>
    entities[type].label
        .split(' ')
        .map((word) => (word === word.toUpperCase() ? word : word.toLowerCase()))
        .join(' ');

interface Props {
    /** The errors and warnings in the scope. */
    urgent: Problem[];
    apart: AdminProblem[];
}

/** What the state of things is, in one sentence, with how much is recorded. */
export function Headline({ urgent, apart }: Props) {
    const { listings } = useDirectory();
    const { scope, setScope, includes } = useScope();
    const summary = useRef<HTMLElement>(null);
    const counts = countsOf(listings, includes, Boolean(scope));
    const shown = counted.filter(
        (type) =>
            counts[type] && !(scope && type === 'client') && !(scope?.entity_type === 'project' && type === 'project'),
    );

    return (
        <section ref={summary} tabIndex={-1} aria-label="Ringkasan" className="flex flex-col gap-2 outline-none">
            {scope && (
                <div className="flex items-center gap-2">
                    <EntityIcon type={scope.entity_type} label={scope.label} size="lg" />
                    <span dir="auto" className="min-w-0 truncate font-medium" title={scope.label}>
                        {scope.label}
                    </span>
                    <Button
                        variant="outline"
                        size="sm"
                        className="ml-auto"
                        onClick={() => {
                            // This button goes away with the scope, and would take the focus along.
                            summary.current?.focus();
                            setScope(null);
                        }}
                    >
                        <IconX /> Tampilkan semua
                    </Button>
                </div>
            )}
            <p className="text-xl font-semibold text-balance">
                {scope ? scopedSentence(urgent.length) : <Sentence urgent={urgent} apart={apart} />}
            </p>
            {shown.length > 0 && (
                <p className="flex flex-wrap gap-x-1.5 text-muted-foreground">
                    {shown.map((type, index) => (
                        <Fragment key={type}>
                            {index > 0 && <span aria-hidden>·</span>}
                            <Link href={entities[type].path} className="hover:text-foreground hover:underline">
                                {counts[type]} {nounOf(type)}
                            </Link>
                        </Fragment>
                    ))}
                </p>
            )}
        </section>
    );
}

const scopedSentence = (count: number) =>
    count > 0 ? `${count} hal perlu dibereskan.` : 'Tidak ada yang perlu segera dibereskan.';

function Sentence({ urgent, apart }: Props) {
    const { listings } = useDirectory();
    const clientCount = listings.filter(({ entity_type }) => entity_type === 'client').length;
    const { atClients, outside, touched, calm } = headlineOf(urgent, clientsOf(listings), clientCount);
    const elsewhere = outside + apart.length;

    if (atClients + elsewhere === 0) {
        return clientCount > 1
            ? `Tidak ada yang perlu segera dibereskan di ${clientCount} klien.`
            : 'Tidak ada yang perlu segera dibereskan.';
    }

    if (touched === 0) {
        return `${elsewhere} hal perlu dibereskan${clientCount > 0 ? ', tidak ada yang di klien.' : '.'}`;
    }

    return [
        `${atClients} hal perlu dibereskan di ${touched} klien${elsewhere > 0 ? `, dan ${elsewhere} lagi di luar klien` : ''}.`,
        calm > 0 && `${calm} klien lainnya tidak punya masalah mendesak.`,
    ]
        .filter(Boolean)
        .join(' ');
}
