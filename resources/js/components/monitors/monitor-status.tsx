import { Status } from '@/components/ui/status';
import { monitorStates, stateOf } from '@/lib/monitors';
import type { Monitor } from '@/types/monitors';

export function MonitorStatus({ monitor }: { monitor: Monitor }) {
    const { label, color } = monitorStates[stateOf(monitor)];

    return <Status color={color}>{label}</Status>;
}
