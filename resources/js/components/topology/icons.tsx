import type { ComponentType, SVGProps } from 'react';
import AppWindow from '~icons/lucide/app-window';
import Boxes from '~icons/lucide/boxes';
import Building from '~icons/lucide/building';
import Cloud from '~icons/lucide/cloud';
import CloudCog from '~icons/lucide/cloud-cog';
import Container from '~icons/lucide/container';
import Database from '~icons/lucide/database';
import DatabaseZap from '~icons/lucide/database-zap';
import EthernetPort from '~icons/lucide/ethernet-port';
import Globe from '~icons/lucide/globe';
import HardDrive from '~icons/lucide/hard-drive';
import Layers from '~icons/lucide/layers';
import Lock from '~icons/lucide/lock';
import Network from '~icons/lucide/network';
import Plug from '~icons/lucide/plug';
import Router from '~icons/lucide/router';
import Server from '~icons/lucide/server';
import Shield from '~icons/lucide/shield';
import Split from '~icons/lucide/split';
import Waypoints from '~icons/lucide/waypoints';
import Workflow from '~icons/lucide/workflow';
import Akamai from '~icons/simple-icons/akamai';
import AmazonWebServices from '~icons/simple-icons/amazonwebservices';
import Apache from '~icons/simple-icons/apache';
import Kafka from '~icons/simple-icons/apachekafka';
import ClickHouse from '~icons/simple-icons/clickhouse';
import Cloudflare from '~icons/simple-icons/cloudflare';
import CloudflarePages from '~icons/simple-icons/cloudflarepages';
import CloudflareWorkers from '~icons/simple-icons/cloudflareworkers';
import Contabo from '~icons/simple-icons/contabo';
import Coolify from '~icons/simple-icons/coolify';
import CPanel from '~icons/simple-icons/cpanel';
import Debian from '~icons/simple-icons/debian';
import DigitalOcean from '~icons/simple-icons/digitalocean';
import Elasticsearch from '~icons/simple-icons/elasticsearch';
import GoDaddy from '~icons/simple-icons/godaddy';
import GoogleCloud from '~icons/simple-icons/googlecloud';
import GoogleMaps from '~icons/simple-icons/googlemaps';
import HaProxy from '~icons/simple-icons/haproxy';
import Hetzner from '~icons/simple-icons/hetzner';
import Hostinger from '~icons/simple-icons/hostinger';
import Kubernetes from '~icons/simple-icons/kubernetes';
import Laravel from '~icons/simple-icons/laravel';
import MariaDb from '~icons/simple-icons/mariadb';
import MicrosoftAzure from '~icons/simple-icons/microsoftazure';
import MikroTik from '~icons/simple-icons/mikrotik';
import MongoDb from '~icons/simple-icons/mongodb';
import MySql from '~icons/simple-icons/mysql';
import Namecheap from '~icons/simple-icons/namecheap';
import Nginx from '~icons/simple-icons/nginx';
import OpnSense from '~icons/simple-icons/opnsense';
import PfSense from '~icons/simple-icons/pfsense';
import Php from '~icons/simple-icons/php';
import Porkbun from '~icons/simple-icons/porkbun';
import Portainer from '~icons/simple-icons/portainer';
import PostgreSql from '~icons/simple-icons/postgresql';
import Proxmox from '~icons/simple-icons/proxmox';
import RabbitMq from '~icons/simple-icons/rabbitmq';
import Redis from '~icons/simple-icons/redis';
import Sqlite from '~icons/simple-icons/sqlite';
import Traefik from '~icons/simple-icons/traefikproxy';
import Ubuntu from '~icons/simple-icons/ubuntu';
import Vultr from '~icons/simple-icons/vultr';
import WhatsApp from '~icons/simple-icons/whatsapp';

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
    'lucide:building': { label: 'Lokasi sendiri', icon: Building },
    'lucide:boxes': { label: 'Cluster', icon: Boxes },
    'lucide:cloud-cog': { label: 'Platform terkelola', icon: CloudCog },
    'lucide:layers': { label: 'Hypervisor', icon: Layers },
    'lucide:server': { label: 'Server, VPS, VM', icon: Server },
    'lucide:container': { label: 'Container', icon: Container },
    'lucide:app-window': { label: 'Aplikasi', icon: AppWindow },
    'lucide:database': { label: 'Database', icon: Database },
    'lucide:database-zap': { label: 'Cache', icon: DatabaseZap },
    'lucide:hard-drive': { label: 'Penyimpanan', icon: HardDrive },
    'lucide:plug': { label: 'Layanan luar', icon: Plug },
    'simple-icons:kubernetes': { label: 'Kubernetes', icon: Kubernetes },
    'simple-icons:nginx': { label: 'Nginx', icon: Nginx },
    'simple-icons:apache': { label: 'Apache', icon: Apache },
    'simple-icons:haproxy': { label: 'HAProxy', icon: HaProxy },
    'simple-icons:traefikproxy': { label: 'Traefik', icon: Traefik },
    'simple-icons:cloudflare': { label: 'Cloudflare', icon: Cloudflare },
    'simple-icons:cloudflareworkers': { label: 'Cloudflare Workers', icon: CloudflareWorkers },
    'simple-icons:cloudflarepages': { label: 'Cloudflare Pages', icon: CloudflarePages },
    'simple-icons:proxmox': { label: 'Proxmox', icon: Proxmox },
    'simple-icons:coolify': { label: 'Coolify', icon: Coolify },
    'simple-icons:mikrotik': { label: 'MikroTik', icon: MikroTik },
    'simple-icons:opnsense': { label: 'OPNsense', icon: OpnSense },
    'simple-icons:pfsense': { label: 'pfSense', icon: PfSense },
    'simple-icons:portainer': { label: 'Portainer', icon: Portainer },
    'simple-icons:ubuntu': { label: 'Ubuntu', icon: Ubuntu },
    'simple-icons:debian': { label: 'Debian', icon: Debian },
    'simple-icons:laravel': { label: 'Laravel', icon: Laravel },
    'simple-icons:php': { label: 'PHP', icon: Php },
    'simple-icons:mysql': { label: 'MySQL', icon: MySql },
    'simple-icons:mariadb': { label: 'MariaDB', icon: MariaDb },
    'simple-icons:postgresql': { label: 'PostgreSQL', icon: PostgreSql },
    'simple-icons:redis': { label: 'Redis', icon: Redis },
    'simple-icons:mongodb': { label: 'MongoDB', icon: MongoDb },
    'simple-icons:elasticsearch': { label: 'Elasticsearch', icon: Elasticsearch },
    'simple-icons:clickhouse': { label: 'ClickHouse', icon: ClickHouse },
    'simple-icons:sqlite': { label: 'SQLite', icon: Sqlite },
    'simple-icons:apachekafka': { label: 'Kafka', icon: Kafka },
    'simple-icons:rabbitmq': { label: 'RabbitMQ', icon: RabbitMq },
    'simple-icons:hostinger': { label: 'Hostinger', icon: Hostinger },
    'simple-icons:digitalocean': { label: 'DigitalOcean', icon: DigitalOcean },
    'simple-icons:akamai': { label: 'Linode', icon: Akamai },
    'simple-icons:contabo': { label: 'Contabo', icon: Contabo },
    'simple-icons:cpanel': { label: 'cPanel', icon: CPanel },
    'simple-icons:godaddy': { label: 'GoDaddy', icon: GoDaddy },
    'simple-icons:hetzner': { label: 'Hetzner', icon: Hetzner },
    'simple-icons:namecheap': { label: 'Namecheap', icon: Namecheap },
    'simple-icons:porkbun': { label: 'Porkbun', icon: Porkbun },
    'simple-icons:vultr': { label: 'Vultr', icon: Vultr },
    'simple-icons:amazonwebservices': { label: 'AWS', icon: AmazonWebServices },
    'simple-icons:googlecloud': { label: 'Google Cloud', icon: GoogleCloud },
    'simple-icons:microsoftazure': { label: 'Microsoft Azure', icon: MicrosoftAzure },
    'simple-icons:googlemaps': { label: 'Google Maps', icon: GoogleMaps },
    'simple-icons:whatsapp': { label: 'WhatsApp', icon: WhatsApp },
};

export function TopologyIcon({ name, className }: { name: string; className?: string }) {
    const Icon = icons[name]?.icon ?? Server;

    return <Icon aria-hidden className={className} />;
}
