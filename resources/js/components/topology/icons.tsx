import type { ComponentType, SVGProps } from 'react';
import AppWindow from '~icons/lucide/app-window';
import Cloud from '~icons/lucide/cloud';
import Container from '~icons/lucide/container';
import Database from '~icons/lucide/database';
import DatabaseZap from '~icons/lucide/database-zap';
import EthernetPort from '~icons/lucide/ethernet-port';
import Globe from '~icons/lucide/globe';
import HardDrive from '~icons/lucide/hard-drive';
import Layers from '~icons/lucide/layers';
import Lock from '~icons/lucide/lock';
import Network from '~icons/lucide/network';
import Router from '~icons/lucide/router';
import Server from '~icons/lucide/server';
import Shield from '~icons/lucide/shield';
import Split from '~icons/lucide/split';
import Waypoints from '~icons/lucide/waypoints';
import Workflow from '~icons/lucide/workflow';
import AmazonWebServices from '~icons/simple-icons/amazonwebservices';
import Apache from '~icons/simple-icons/apache';
import Cloudflare from '~icons/simple-icons/cloudflare';
import Debian from '~icons/simple-icons/debian';
import DigitalOcean from '~icons/simple-icons/digitalocean';
import GoogleCloud from '~icons/simple-icons/googlecloud';
import Hostinger from '~icons/simple-icons/hostinger';
import Laravel from '~icons/simple-icons/laravel';
import MariaDb from '~icons/simple-icons/mariadb';
import MicrosoftAzure from '~icons/simple-icons/microsoftazure';
import MySql from '~icons/simple-icons/mysql';
import Nginx from '~icons/simple-icons/nginx';
import Php from '~icons/simple-icons/php';
import PostgreSql from '~icons/simple-icons/postgresql';
import Proxmox from '~icons/simple-icons/proxmox';
import Redis from '~icons/simple-icons/redis';
import Ubuntu from '~icons/simple-icons/ubuntu';

interface NamedIcon {
    label: string;
    icon: ComponentType<SVGProps<SVGSVGElement>>;
}

/** Every icon the map can use, by its Iconify name. They are built in, so nothing is fetched to draw them. */
export const icons: Record<string, NamedIcon> = {
    'lucide:globe': { label: 'Internet', icon: Globe },
    'lucide:waypoints': { label: 'DNS', icon: Waypoints },
    'lucide:ethernet-port': { label: 'IP', icon: EthernetPort },
    'lucide:cloud': { label: 'ISP, cloud, CDN', icon: Cloud },
    'lucide:router': { label: 'NAT', icon: Router },
    'lucide:shield': { label: 'Firewall', icon: Shield },
    'lucide:split': { label: 'Reverse proxy', icon: Split },
    'lucide:workflow': { label: 'Load balancer', icon: Workflow },
    'lucide:lock': { label: 'Sertifikat SSL', icon: Lock },
    'lucide:network': { label: 'Jaringan (LAN)', icon: Network },
    'lucide:layers': { label: 'Hypervisor', icon: Layers },
    'lucide:server': { label: 'Server, VPS, VM', icon: Server },
    'lucide:container': { label: 'Container', icon: Container },
    'lucide:app-window': { label: 'Aplikasi', icon: AppWindow },
    'lucide:database': { label: 'Database', icon: Database },
    'lucide:database-zap': { label: 'Cache', icon: DatabaseZap },
    'lucide:hard-drive': { label: 'Penyimpanan', icon: HardDrive },
    'simple-icons:nginx': { label: 'Nginx', icon: Nginx },
    'simple-icons:apache': { label: 'Apache', icon: Apache },
    'simple-icons:cloudflare': { label: 'Cloudflare', icon: Cloudflare },
    'simple-icons:proxmox': { label: 'Proxmox', icon: Proxmox },
    'simple-icons:ubuntu': { label: 'Ubuntu', icon: Ubuntu },
    'simple-icons:debian': { label: 'Debian', icon: Debian },
    'simple-icons:laravel': { label: 'Laravel', icon: Laravel },
    'simple-icons:php': { label: 'PHP', icon: Php },
    'simple-icons:mysql': { label: 'MySQL', icon: MySql },
    'simple-icons:mariadb': { label: 'MariaDB', icon: MariaDb },
    'simple-icons:postgresql': { label: 'PostgreSQL', icon: PostgreSql },
    'simple-icons:redis': { label: 'Redis', icon: Redis },
    'simple-icons:hostinger': { label: 'Hostinger', icon: Hostinger },
    'simple-icons:digitalocean': { label: 'DigitalOcean', icon: DigitalOcean },
    'simple-icons:amazonwebservices': { label: 'AWS', icon: AmazonWebServices },
    'simple-icons:googlecloud': { label: 'Google Cloud', icon: GoogleCloud },
    'simple-icons:microsoftazure': { label: 'Microsoft Azure', icon: MicrosoftAzure },
};

export function TopologyIcon({ name, className }: { name: string; className?: string }) {
    const Icon = icons[name]?.icon ?? Server;

    return <Icon aria-hidden className={className} />;
}
