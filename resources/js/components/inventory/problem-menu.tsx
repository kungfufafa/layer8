import { usePage } from '@inertiajs/react';
import { IconDotsVertical } from '@tabler/icons-react';

import { IncidentItems } from '@/components/incident-items';
import { Button } from '@/components/ui/button';
import { DropdownMenu, DropdownMenuContent, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { useDirectory } from '@/hooks/use-directory';
import { useAbilities } from '@/hooks/use-role';
import { canPlanWorkFor, incidentOfProblem, questionAbout } from '@/lib/incidents';
import { windowHref, windowTargetOf } from '@/lib/maintenance';
import type { Problem } from '@/types/inventory';

/** What else can be done about a problem than solving it right away. */
export function ProblemMenu({ problem }: { problem: Problem }) {
    const { url } = usePage();
    const { find } = useDirectory();
    const abilities = useAbilities();
    const incident = incidentOfProblem(problem, abilities, find);
    const canPlan = abilities.canEdit && canPlanWorkFor(problem);

    return (
        <DropdownMenu>
            <DropdownMenuTrigger
                render={<Button variant="ghost" size="icon-sm" aria-label={`Aksi untuk ${incident.title}`} />}
            >
                <IconDotsVertical />
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="w-auto">
                <IncidentItems
                    incident={incident}
                    question={questionAbout(incident)}
                    windowHref={
                        canPlan
                            ? windowHref({
                                  target: windowTargetOf(problem.entity, find),
                                  reason: `Menangani ${incident.title}`,
                                  back: url,
                              })
                            : undefined
                    }
                />
            </DropdownMenuContent>
        </DropdownMenu>
    );
}
