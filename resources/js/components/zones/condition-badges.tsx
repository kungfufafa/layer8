import { Badge } from '@/components/ui/badge';
import { issueKinds } from '@/lib/zones';
import type { IssueKind, ZoneDomain } from '@/types/zones';

/** How tidy the DNS of a domain is. */
export function ConditionBadges({ domain: { mail, issues } }: { domain: ZoneDomain }) {
    if (!mail) {
        return <Badge>Belum dicek</Badge>;
    }

    const kinds = (Object.keys(issueKinds) as IssueKind[])
        .map((kind) => ({ kind, count: issues.filter((issue) => issue.kind === kind).length }))
        .filter(({ count }) => count > 0);

    if (kinds.length === 0) {
        return <Badge variant="green">Rapi</Badge>;
    }

    return kinds.map(({ kind, count }) => (
        <Badge key={kind} variant={issueKinds[kind].color}>
            {count} {issueKinds[kind].label.toLowerCase()}
        </Badge>
    ));
}
