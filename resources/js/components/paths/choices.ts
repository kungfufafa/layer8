import { lifecycles } from '@/lib/inventory';
import type { Lifecycle } from '@/types/inventory';

export const recordTypeChoices = { A: 'A (IPv4)', AAAA: 'AAAA (IPv6)', CNAME: 'CNAME (Alias)' };
export const yesNoChoices = { true: 'Ya', false: 'Tidak' };
export const exposureChoices = { public: 'Publik', internal: 'Internal', partner: 'Partner' };
export const hopCategoryChoices = { proxy: 'Proxy', forwarding: 'Penerus (NAT, firewall)' };
export const tlsModeChoices = {
    terminate: 'Dibuka di sini (terminate)',
    passthrough: 'Diteruskan apa adanya (passthrough)',
    reencrypt: 'Dibuka lalu dienkripsi lagi (reencrypt)',
};
export const protocolChoices = { tcp: 'TCP', udp: 'UDP' };
export const computeCategoryChoices = { host: 'Server', cluster: 'Cluster', managed_platform: 'Platform terkelola' };
export const hostTypeChoices = {
    vps: 'VPS',
    vm: 'VM',
    bare_metal: 'Server fisik',
    cloud_instance: 'Instance cloud',
    container_host: 'Host container',
};
export const ownershipChoices = { self_owned: 'Milik sendiri', paid: 'Sewa' };
export const roleChoices = { web: 'Web', worker: 'Worker', scheduler: 'Scheduler' };
export const tierChoices = {
    '1': 'Tier 1 (paling penting)',
    '2': 'Tier 2',
    '3': 'Tier 3',
    '4': 'Tier 4',
    '5': 'Tier 5',
};
export const lifecycleChoices = Object.fromEntries(
    Object.entries(lifecycles).map(([key, value]) => [key, value.label]),
) as Record<Lifecycle, string>;
