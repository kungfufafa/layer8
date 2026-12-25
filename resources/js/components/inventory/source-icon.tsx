import { cn } from 'cn';
import type { ComponentType, SVGProps } from 'react';
import Cloud from '~icons/lucide/cloud';
import Container from '~icons/lucide/container';
import Akamai from '~icons/simple-icons/akamai';
import Cloudflare from '~icons/simple-icons/cloudflare';
import Contabo from '~icons/simple-icons/contabo';
import Coolify from '~icons/simple-icons/coolify';
import CPanel from '~icons/simple-icons/cpanel';
import DigitalOcean from '~icons/simple-icons/digitalocean';
import GoDaddy from '~icons/simple-icons/godaddy';
import Hetzner from '~icons/simple-icons/hetzner';
import Hostinger from '~icons/simple-icons/hostinger';
import Kubernetes from '~icons/simple-icons/kubernetes';
import MikroTik from '~icons/simple-icons/mikrotik';
import Namecheap from '~icons/simple-icons/namecheap';
import OpnSense from '~icons/simple-icons/opnsense';
import PfSense from '~icons/simple-icons/pfsense';
import Porkbun from '~icons/simple-icons/porkbun';
import Portainer from '~icons/simple-icons/portainer';
import Proxmox from '~icons/simple-icons/proxmox';
import Vultr from '~icons/simple-icons/vultr';

import type { Source } from '@/types/inventory';

interface Mark {
    icon: ComponentType<SVGProps<SVGSVGElement>>;
    color: string;
}

const marks: Record<Source, Mark> = {
    hostinger: { icon: Hostinger, color: 'text-[#673de6] dark:text-[#8f6fff]' },
    cloudflare: { icon: Cloudflare, color: 'text-[#f38020]' },
    cpanel: { icon: CPanel, color: 'text-[#ff6c2c]' },
    whm: { icon: CPanel, color: 'text-[#ff6c2c]' },
    proxmox: { icon: Proxmox, color: 'text-[#e57000]' },
    digitalocean: { icon: DigitalOcean, color: 'text-[#0080ff]' },
    vultr: { icon: Vultr, color: 'text-[#007bfc]' },
    // It belongs to Akamai, which gave it its own mark...
    linode: { icon: Akamai, color: 'text-[#0096d6]' },
    hetzner: { icon: Hetzner, color: 'text-[#d50c2d]' },
    contabo: { icon: Contabo, color: 'text-[#00aaeb]' },
    idcloudhost: { icon: Cloud, color: 'text-foreground-secondary' },
    namecheap: { icon: Namecheap, color: 'text-[#de3723]' },
    godaddy: { icon: GoDaddy, color: 'text-[#00a4a6] dark:text-[#1bdbdb]' },
    porkbun: { icon: Porkbun, color: 'text-[#ef7878]' },
    mikrotik: { icon: MikroTik, color: 'text-[#293239] dark:text-[#c3ccd3]' },
    opnsense: { icon: OpnSense, color: 'text-[#d94f00]' },
    pfsense: { icon: PfSense, color: 'text-[#212121] dark:text-[#d0d0d0]' },
    coolify: { icon: Coolify, color: 'text-[#6b16ed] dark:text-[#a274ff]' },
    dokploy: { icon: Container, color: 'text-foreground-secondary' },
    portainer: { icon: Portainer, color: 'text-[#13bef9]' },
    kubernetes: { icon: Kubernetes, color: 'text-[#326ce5]' },
};

export function SourceIcon({ source, className }: { source: Source; className?: string }) {
    const { icon: Icon, color } = marks[source];

    return <Icon aria-hidden className={cn('size-5 shrink-0', color, className)} />;
}
