import { formatDuration } from '@/lib/monitors';
import type { MailDomain, MailService } from '@/types/mail';

/** What can be wrong with the email of a domain, in a few words. */
export const mailIssues: Record<string, string> = {
    nameservers_silent: 'DNS tidak menjawab',
    mail_undeliverable: 'Tidak bisa masuk',
    mail_detour: 'Mampir dulu',
    mail_split: 'MX bercampur',
    mail_server_slow: 'Server lambat',
    spf_broken: 'SPF rusak',
    spf_missing: 'SPF belum ada',
    spf_incomplete: 'SPF kurang',
    dkim_missing: 'DKIM tidak ada',
    dmarc_missing: 'DMARC belum ada',
};

export const issuesOf = ({ problems }: MailDomain) => problems.filter(({ code }) => code in mailIssues);

/** Email that is handed over within this time wasn't held back. */
const HELD_AFTER = 60_000;

export interface MailStop {
    place: string;
    hosts: string[];
    arrived_at: number;
    /** How long it took until the next stop had it. */
    held: number;
}

export interface SenderCheck {
    name: string;
    result: string;
}

export interface MailTrace {
    stops: MailStop[];
    total: number;
    /** Where it was held back the longest, if it was. */
    slowest: number | null;
    checks: SenderCheck[];
}

function timeOf(text: string | undefined) {
    // Time zones are repeated by name, such as `+0700 (WIB)`...
    const time = Date.parse(text?.replace(/\([^)]*\)/g, '').trim() ?? '');

    return Number.isNaN(time) ? null : time;
}

function placeOf(host: string, services: MailService[]) {
    const service = services.find(({ domains }) =>
        domains.some((domain) => host === domain || host.endsWith(`.${domain}`)),
    );

    return service?.name ?? host;
}

/** Whether it says which server this is, unlike the addresses that servers use among themselves. */
const isNamed = (host: string) => /[a-z]/.test(host) && host.includes('.') && !host.includes(':');

/** Reads which servers an email passed and when, from the lines that each of them put on top of it. */
export function traceEmail(source: string, services: MailService[]): MailTrace | null {
    const start = source.search(/^received:/im);

    if (start < 0) {
        return null;
    }

    // The first empty line after them ends the headers...
    const end = source.slice(start).search(/\r?\n[ \t]*\r?\n/);
    const headers = source.slice(0, end < 0 ? undefined : start + end).replace(/\r?\n[ \t]+/g, ' ');
    const valuesOf = (name: string) =>
        [...headers.matchAll(new RegExp(`^${name}:(.*)$`, 'gim'))].map(([, value]) => value.trim());

    const stops: MailStop[] = [];
    let started_at: number | null = null;
    let latest = 0;

    for (const line of valuesOf('received').reverse()) {
        const arrived_at = timeOf(line.split(';').at(-1));
        const host = line
            .match(/\bby\s+([^\s;()]+)/i)?.[1]
            .toLowerCase()
            .replace(/\.$/, '');

        if (arrived_at === null || !host) {
            continue;
        }

        latest = Math.max(latest, arrived_at);

        if (!isNamed(host)) {
            started_at ??= arrived_at;
            continue;
        }

        const place = placeOf(host, services);
        const previous = stops.at(-1);

        if (previous?.place === place) {
            previous.hosts = [...new Set([...previous.hosts, host])];
        } else {
            const isFirst = stops.length === 0;
            stops.push({ place, hosts: [host], arrived_at: (isFirst && started_at) || arrived_at, held: 0 });
        }
    }

    if (stops.length === 0) {
        return null;
    }

    const sent_at = timeOf(valuesOf('date')[0]);

    if (sent_at !== null) {
        stops.unshift({ place: 'Pengirim', hosts: [], arrived_at: sent_at, held: 0 });
    }

    // The clocks of servers differ, so that email can seem to arrive before it was sent...
    stops.forEach((stop, index) => {
        stop.held = Math.max(0, (stops[index + 1]?.arrived_at ?? latest) - stop.arrived_at);
    });

    const longest = Math.max(...stops.map(({ held }) => held));

    return {
        stops,
        total: Math.max(0, latest - stops[0].arrived_at),
        slowest: longest >= HELD_AFTER ? stops.findIndex(({ held }) => held === longest) : null,
        checks: checksIn(valuesOf('authentication-results')[0] ?? ''),
    };
}

/** What the last server thought about whether the email is really from its sender. */
function checksIn(results: string): SenderCheck[] {
    return ['spf', 'dkim', 'dmarc'].flatMap((method) => {
        const result = results.match(new RegExp(`\\b${method}=([a-z]+)`, 'i'))?.[1].toLowerCase();

        return result ? { name: method.toUpperCase(), result } : [];
    });
}

export const formatDelay = (milliseconds: number) =>
    milliseconds < 60_000 ? `${Math.round(milliseconds / 1000)} detik` : formatDuration(milliseconds);
