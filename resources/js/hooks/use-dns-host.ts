import { usePage } from '@inertiajs/react';

const publishable = ['A', 'AAAA', 'CNAME'];

/** The name of the linked account where a DNS record can be changed from here, if there is one. */
export function useDnsHost(): (subdomainId: unknown, recordType: unknown) => string | undefined {
    const hosts = (usePage().props.dns_hosts as Record<string, string> | undefined) ?? {};

    return (subdomainId, recordType) =>
        publishable.includes(String(recordType)) ? hosts[String(subdomainId)] : undefined;
}
