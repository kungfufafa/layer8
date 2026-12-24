import type { Problem } from '@/types/inventory';

export interface MailServer {
    host: string;
    addresses: string[];
    greeting_ms: number | null;
}

/** Which places the email of a domain passes until someone can read it. */
export interface MailRoute {
    dns_host: string | null;
    /** Where email arrives, first choice first. */
    arrivals: string[];
    mailbox: string | null;
    is_detour: boolean;
    records: {
        is_broken: boolean;
        nameservers: string[];
        servers: MailServer[];
        spf: { text: string } | null;
        dmarc: string | null;
        dkim: string[];
    };
    checked_at: string;
}

export interface MailDomain {
    id: number;
    name: string;
    registrar: string | null;
    /** Nothing when it wasn't looked up yet. */
    route: MailRoute | null;
    problems: Problem[];
}

export interface MailService {
    name: string;
    domains: string[];
}
