import { Link } from '@inertiajs/react';
import { Fragment } from 'react';

import type { Destination } from '@/types/backups';

/** The storages of a schedule by name, each leading to its own page, where its encryption and keys are set. */
export function StorageLinks({ storages }: { storages: Pick<Destination, 'id' | 'name'>[] }) {
    return storages.map(({ id, name }, index) => (
        <Fragment key={id}>
            {index > 0 && ' dan '}
            <Link href={`/backup-destinations/${id}`} className="underline-offset-2 hover:underline">
                {name}
            </Link>
        </Fragment>
    ));
}
