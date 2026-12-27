import { connectionFailures, syncFailures } from '@/lib/differences';
import { formatDateTime } from '@/lib/inventory';
import type { Interruption } from '@/types/interruptions';

const processes = {
    scheduler: {
        title: 'Penjadwal Layer8 tidak jalan',
        hint: 'Sinkronisasi, pemantauan, dan backup berhenti sampai schedule:work dijalankan lagi.',
    },
    worker: {
        title: 'Worker Layer8 tidak jalan',
        hint: 'Backup dan evaluasi AI menunggu sampai queue:work dijalankan lagi.',
    },
    web: {
        title: 'Halaman web Layer8 tidak jalan',
        hint: 'Layer8 tidak bisa dibuka sampai serve dijalankan lagi.',
    },
};

/** What it's about, as the page's marks of what is muted know it. */
export function keyOfInterruption(interruption: Interruption) {
    switch (interruption.kind) {
        case 'process':
            return `process:${interruption.process}`;
        case 'account':
            return `linked_account:${interruption.id}`;
        case 'server':
            return `compute_node:${interruption.id}`;
    }
}

export function describeInterruption(interruption: Interruption) {
    const { since } = interruption;

    if (interruption.kind === 'process') {
        const { title, hint } = processes[interruption.process];

        return { title, hint: since ? `${hint} Terakhir jalan ${formatDateTime(since)}.` : hint };
    }

    const { kind, name, failure } = interruption;
    const failures = kind === 'account' ? syncFailures : connectionFailures;
    const reason = failure ? failures[failure] : 'Sinkronisasinya tidak jalan. Rinciannya ada di log aplikasi.';

    return {
        title: `${name}: tidak bisa dibaca`,
        hint: since ? `${reason} Datanya dari ${formatDateTime(since)}.` : reason,
    };
}

/** Whether something has to run for a part of Layer8 to stay up to date, but doesn't. */
export const hasStopped = (interruptions: Interruption[], ...needed: ('scheduler' | 'worker')[]) =>
    interruptions.some(
        (interruption) => interruption.kind === 'process' && needed.some((process) => process === interruption.process),
    );
