import { EntityChip } from '@/components/inventory/entity-chip';
import { KindName, Unknown } from '@/components/inventory/attributes';
import { entities } from '@/lib/entities';
import { isEntityKey, isNewKey } from '@/lib/evaluations';
import { formatDate, formatMoney, lifecycles, splitTags } from '@/lib/inventory';
import type { Suggestion } from '@/types/evaluations';
import type { EntityType, Lifecycle } from '@/types/inventory';

interface Props {
    type: EntityType;
    field: string;
    value: Suggestion['value'];
}

/** A value that was suggested for a field, the way that it's shown elsewhere. */
export function SuggestionValue({ type, field: name, value }: Props) {
    const field = entities[type].fields.find((field) => field.name === name);

    if (value === null) {
        return <Unknown>kosong</Unknown>;
    }

    if (isEntityKey(value)) {
        return <EntityChip entity={value} />;
    }

    if (isNewKey(value)) {
        return <span className="font-medium wrap-anywhere">{value.label} (baru)</span>;
    }

    if (typeof value === 'boolean') {
        return value ? 'Ya' : 'Tidak';
    }

    if (name === 'lifecycle') {
        return lifecycles[value as Lifecycle].label;
    }

    switch (field?.type) {
        case 'choice':
            return field.choices[String(value)] ?? value;
        case 'kind':
            return <KindName category={field.category} kind={String(value)} />;
        case 'kinds':
            return splitTags(String(value)).map((kind) => (
                <KindName key={kind} category={field.category} kind={kind} />
            ));
        case 'price':
            return type === 'domain' ? formatMoney(String(value)) : value;
        case 'date':
            return formatDate(String(value));
        default:
            return <span className="wrap-anywhere">{value}</span>;
    }
}
