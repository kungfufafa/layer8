import { queryOf } from '@/lib/navigation';

/** What whoever installed Layer8 goes through, one question at a time. */
export const installSteps = ['start', 'source', 'check', 'alerts', 'done'] as const;

export type InstallStep = (typeof installSteps)[number];

/** What is there already, however it got there. */
export interface Progress {
    hasData: boolean;
    hasAlerts: boolean;
}

/** The step that the link asks for, or the one where someone who left is back at. None asks about what isn't there. */
export function installStepOf(url: string, { hasData, hasAlerts }: Progress): InstallStep {
    const asked = installSteps.find((step) => step === queryOf(url).get('step'));

    if (asked) {
        return asked === 'check' && !hasData ? 'source' : asked;
    }

    return !hasData ? 'start' : hasAlerts ? 'done' : 'check';
}

export const linkToStep = (step: string) => `/onboarding?step=${step}`;
