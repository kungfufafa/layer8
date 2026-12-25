import type { Source } from '@/types/inventory';

export interface ZoneRecord {
    name: string;
    type: string;
    content: string;
}

export type Purpose =
    | 'host'
    | 'mail_server'
    | 'mail_host'
    | 'mail_setup'
    | 'webmail'
    | 'panel'
    | 'sender_list'
    | 'sender_key'
    | 'sender_policy'
    | 'proof'
    | 'certificate_proof'
    | 'certificate_rule'
    | 'nameserver'
    | 'service'
    | 'other';

export interface ReviewedRecord extends ZoneRecord {
    key: string;
    purpose: Purpose;
    /** What it leads to or belongs to, if that's known. */
    about: string | null;
    is_editable: boolean;
    /** Set when someone said that it has to stay. */
    kept_id: number | null;
}

export type IssueKind = 'conflict' | 'missing' | 'useless' | 'unsure';

export type ZoneIssue =
    | 'mail_split'
    | 'mail_verification'
    | 'mail_setup_elsewhere'
    | 'mail_setup_unused'
    | 'old_webmail'
    | 'mail_host_unused'
    | 'hosting_keeps_mail'
    | 'panel_hosts'
    | 'old_hosting'
    | 'key_revoked'
    | 'key_unused'
    | 'key_of_hosting'
    | 'spf_broken'
    | 'spf_missing'
    | 'dmarc_repeated'
    | 'dmarc_missing'
    | 'temporary_proof'
    | 'proof_unused'
    | 'dead_alias'
    | 'retired_server'
    | 'not_served'
    | 'long_down';

export interface ListFault {
    kind: 'repeated' | 'glued' | 'invalid_term' | 'empty_include' | 'missing_sender' | 'old_sender';
    detail?: string;
}

export interface ZoneFinding {
    code: ZoneIssue;
    kind: IssueKind;
    about: string[];
    faults: ListFault[];
    /** The keys of the records that should go. */
    remove: string[];
    add: ZoneRecord[];
}

/** Where the mailboxes of a domain are. Nothing when only a person can tell which choice is right. */
export interface MailHome {
    place: string | null;
    choices: string[];
}

export interface ZoneReview {
    mail: MailHome;
    records: ReviewedRecord[];
    findings: ZoneFinding[];
    checked_at: string;
}

export interface ZoneEdit {
    id: number;
    removed: ZoneRecord[];
    added: ZoneRecord[];
    /** The hosting that was told whether the email of the domain is its own, if one was. */
    mail_account_id: number | null;
    is_mail_local: boolean;
    changed_by: string;
    changed_at: string;
    undone_at: string | null;
}

export interface ZoneDomain {
    id: number;
    name: string;
    dns_host: string | null;
    /** The linked account where its DNS can be changed. */
    account: string | null;
    /** Nothing when its DNS wasn't read yet. */
    mail: MailHome | null;
    records: number | null;
    issues: Pick<ZoneFinding, 'code' | 'kind'>[];
}

export interface Zone {
    domain_id: number;
    account: { name: string; source: Source } | null;
    review: ZoneReview | null;
    edits: ZoneEdit[];
}
