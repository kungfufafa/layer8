import { usePage } from '@inertiajs/react';

import { useDirectory } from '@/hooks/use-directory';

const publishable = ['A', 'AAAA', 'CNAME'];

/** The name of the linked account where a DNS record can be changed from here, if there is one. */
export function useDnsHost(): (subdomainId: unknown, recordType: unknown) => string | undefined {
    const hosts = Object.entries((usePage().props.dns_hosts as Record<string, string> | undefined) ?? {});
    const { find } = useDirectory();

    return (subdomainId, recordType) => {
        if (hosts.length === 0 || !publishable.includes(String(recordType))) {
            return undefined;
        }

        const hostname = find({ entity_type: 'subdomain', id: Number(subdomainId) })?.label ?? '';

        return hosts.find(([domain]) => hostname === domain || hostname.endsWith(`.${domain}`))?.[1];
    };
}
