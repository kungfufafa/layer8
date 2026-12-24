import { Badge } from '@/components/ui/badge';
import { severities } from '@/lib/inventory';
import { issuesOf, mailIssues } from '@/lib/mail';
import type { MailDomain } from '@/types/mail';

/** How the email of a domain is doing. */
export function IssueBadges({ domain }: { domain: MailDomain }) {
    const issues = issuesOf(domain);

    if (!domain.route) {
        return <Badge>Belum dicek</Badge>;
    }

    if (issues.length > 0) {
        return issues.map(({ code, severity }) => (
            <Badge key={code} variant={severities[severity].color}>
                {mailIssues[code]}
            </Badge>
        ));
    }

    return domain.route.arrivals.length > 0 ? (
        <Badge variant="green">Lancar</Badge>
    ) : (
        <Badge>Tidak menerima email</Badge>
    );
}
