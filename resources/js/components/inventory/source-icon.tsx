import { cn } from 'cn';
import type { ComponentType, SVGProps } from 'react';
import Cloud from '~icons/lucide/cloud';
import Container from '~icons/lucide/container';
import Akamai from '~icons/simple-icons/akamai';
import AlibabaCloud from '~icons/simple-icons/alibabacloud';
import AmazonWebServices from '~icons/simple-icons/amazonwebservices';
import Cloudflare from '~icons/simple-icons/cloudflare';
import Contabo from '~icons/simple-icons/contabo';
import Coolify from '~icons/simple-icons/coolify';
import CPanel from '~icons/simple-icons/cpanel';
import DigitalOcean from '~icons/simple-icons/digitalocean';
import Fastly from '~icons/simple-icons/fastly';
import Gandi from '~icons/simple-icons/gandi';
import GoDaddy from '~icons/simple-icons/godaddy';
import Google from '~icons/simple-icons/google';
import GoogleCloud from '~icons/simple-icons/googlecloud';
import Hetzner from '~icons/simple-icons/hetzner';
import Hostinger from '~icons/simple-icons/hostinger';
import Kubernetes from '~icons/simple-icons/kubernetes';
import Microsoft from '~icons/simple-icons/microsoft';
import MicrosoftAzure from '~icons/simple-icons/microsoftazure';
import MikroTik from '~icons/simple-icons/mikrotik';
import Namecheap from '~icons/simple-icons/namecheap';
import Netlify from '~icons/simple-icons/netlify';
import OpnSense from '~icons/simple-icons/opnsense';
import Ovh from '~icons/simple-icons/ovh';
import PfSense from '~icons/simple-icons/pfsense';
import Porkbun from '~icons/simple-icons/porkbun';
import Portainer from '~icons/simple-icons/portainer';
import Proxmox from '~icons/simple-icons/proxmox';
import Vercel from '~icons/simple-icons/vercel';
import Vultr from '~icons/simple-icons/vultr';

import type { Source } from '@/types/inventory';

interface Mark {
    icon: ComponentType<SVGProps<SVGSVGElement>>;
    color: string;
}

const brands = {
    akamai: { icon: Akamai, color: 'text-[#0096d6]' },
    alibabacloud: { icon: AlibabaCloud, color: 'text-[#ff6a00]' },
    aws: { icon: AmazonWebServices, color: 'text-[#ff9900]' },
    azure: { icon: MicrosoftAzure, color: 'text-[#0078d4] dark:text-[#3a96dd]' },
    cloudflare: { icon: Cloudflare, color: 'text-[#f38020]' },
    contabo: { icon: Contabo, color: 'text-[#00aaeb]' },
    digitalocean: { icon: DigitalOcean, color: 'text-[#0080ff]' },
    fastly: { icon: Fastly, color: 'text-[#ff282d]' },
    gandi: { icon: Gandi, color: 'text-[#6640fe] dark:text-[#9d85ff]' },
    godaddy: { icon: GoDaddy, color: 'text-[#00a4a6] dark:text-[#1bdbdb]' },
    google: { icon: Google, color: 'text-[#4285f4]' },
    googlecloud: { icon: GoogleCloud, color: 'text-[#4285f4]' },
    hetzner: { icon: Hetzner, color: 'text-[#d50c2d]' },
    hostinger: { icon: Hostinger, color: 'text-[#673de6] dark:text-[#8f6fff]' },
    microsoft: { icon: Microsoft, color: 'text-[#0078d4] dark:text-[#3a96dd]' },
    namecheap: { icon: Namecheap, color: 'text-[#de3723]' },
    netlify: { icon: Netlify, color: 'text-[#00a99d] dark:text-[#00c7b7]' },
    ovh: { icon: Ovh, color: 'text-[#123f6d] dark:text-[#6d9fd8]' },
    porkbun: { icon: Porkbun, color: 'text-[#ef7878]' },
    vercel: { icon: Vercel, color: 'text-foreground' },
    vultr: { icon: Vultr, color: 'text-[#007bfc]' },
} satisfies Record<string, Mark>;

const marks: Record<Source, Mark> = {
    hostinger: brands.hostinger,
    cloudflare: brands.cloudflare,
    cpanel: { icon: CPanel, color: 'text-[#ff6c2c]' },
    whm: { icon: CPanel, color: 'text-[#ff6c2c]' },
    proxmox: { icon: Proxmox, color: 'text-[#e57000]' },
    digitalocean: brands.digitalocean,
    vultr: brands.vultr,
    // It belongs to Akamai, which gave it its own mark...
    linode: brands.akamai,
    hetzner: brands.hetzner,
    contabo: brands.contabo,
    idcloudhost: { icon: Cloud, color: 'text-foreground-secondary' },
    namecheap: brands.namecheap,
    godaddy: brands.godaddy,
    porkbun: brands.porkbun,
    mikrotik: { icon: MikroTik, color: 'text-[#293239] dark:text-[#c3ccd3]' },
    opnsense: { icon: OpnSense, color: 'text-[#d94f00]' },
    pfsense: { icon: PfSense, color: 'text-[#212121] dark:text-[#d0d0d0]' },
    coolify: { icon: Coolify, color: 'text-[#6b16ed] dark:text-[#a274ff]' },
    dokploy: { icon: Container, color: 'text-foreground-secondary' },
    portainer: { icon: Portainer, color: 'text-[#13bef9]' },
    kubernetes: { icon: Kubernetes, color: 'text-[#326ce5]' },
};

/** The words that a provider's name starts with, the longer ones first, such as “GoDaddy.com, LLC”. */
const names: [start: string, brand: keyof typeof brands][] = [
    ['google cloud', 'googlecloud'],
    ['google', 'google'],
    ['amazon web services', 'aws'],
    ['amazon', 'aws'],
    ['aws', 'aws'],
    ['microsoft azure', 'azure'],
    ['azure', 'azure'],
    ['microsoft', 'microsoft'],
    ['alibaba', 'alibabacloud'],
    ['aliyun', 'alibabacloud'],
    ['akamai', 'akamai'],
    ['linode', 'akamai'],
    ['cloudflare', 'cloudflare'],
    ['contabo', 'contabo'],
    ['digital ocean', 'digitalocean'],
    ['digitalocean', 'digitalocean'],
    ['fastly', 'fastly'],
    ['gandi', 'gandi'],
    ['go daddy', 'godaddy'],
    ['godaddy', 'godaddy'],
    ['hetzner', 'hetzner'],
    ['hostinger', 'hostinger'],
    ['namecheap', 'namecheap'],
    ['netlify', 'netlify'],
    ['ovh', 'ovh'],
    ['ovhcloud', 'ovh'],
    ['porkbun', 'porkbun'],
    ['vercel', 'vercel'],
    ['vultr', 'vultr'],
];

/** The mark of a provider that is known by its name, which a provider that was added by hand has too. */
export function brandOf(name: string): Mark | undefined {
    const words = name
        .toLowerCase()
        .split(/[^a-z0-9]+/)
        .filter(Boolean)
        .join(' ');
    const found = names.find(([start]) => words === start || words.startsWith(`${start} `));

    return found && brands[found[1]];
}

export function MarkIcon({ mark: { icon: Icon, color }, className }: { mark: Mark; className?: string }) {
    return <Icon aria-hidden className={cn('size-5 shrink-0', color, className)} />;
}

export function SourceIcon({ source, className }: { source: Source; className?: string }) {
    return <MarkIcon mark={marks[source]} className={className} />;
}
