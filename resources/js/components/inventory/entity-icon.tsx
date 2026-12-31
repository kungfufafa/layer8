import { cn } from 'cn';

import { IconBox } from '@/components/icon-box';
import { brandOf, MarkIcon } from '@/components/inventory/source-icon';
import { entities } from '@/lib/entities';
import { hueOf, initialsOf, sectionOf, sections, tintOf } from '@/lib/sections';
import type { EntityType } from '@/types/inventory';

const monogramSizes = {
    sm: 'size-4 rounded-[4px] text-[8px]',
    md: 'size-5 rounded-[5px] text-[9px]',
    lg: 'size-6 rounded-md text-[10px]',
    xl: 'size-9 rounded-lg text-sm',
};

/** A client, by the letters of its name on a tint of its own. */
export function Monogram({
    name,
    size = 'sm',
    className,
}: {
    name: string;
    size?: keyof typeof monogramSizes;
    className?: string;
}) {
    return (
        <span
            aria-hidden
            className={cn(
                'inline-flex shrink-0 items-center justify-center leading-none font-semibold tracking-tight corner-round',
                monogramSizes[size],
                tintOf(name).tile,
                className,
            )}
        >
            {initialsOf(name)}
        </span>
    );
}

interface Props {
    type: EntityType;
    label?: string;
    /** `lg` sits in a box, for lists of mixed things such as search results. */
    size?: 'sm' | 'md' | 'lg';
    className?: string;
}

/** What is drawn in front of an item's name: a client's letters, a provider's mark, or the icon of its kind. */
export function EntityIcon({ type, label, size = 'sm', className }: Props) {
    if (type === 'client' && label) {
        return <Monogram name={label} size={size} className={className} />;
    }

    const mark = type === 'provider' && label ? brandOf(label) : undefined;

    if (size === 'lg') {
        return mark ? (
            <IconBox>
                <MarkIcon mark={mark} className="size-4" />
            </IconBox>
        ) : (
            <IconBox icon={entities[type].icon} hue={sections[sectionOf[type]].hue} />
        );
    }

    const sizing = size === 'md' ? 'size-4' : 'size-3.5';

    if (mark) {
        return <MarkIcon mark={mark} className={cn(sizing, className)} />;
    }

    const Icon = entities[type].icon;

    return <Icon aria-hidden className={cn('shrink-0', sizing, hueOf(type).text, className)} />;
}
