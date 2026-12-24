import { useHttp } from '@inertiajs/react';
import { IconList } from '@tabler/icons-react';
import { toast } from 'sonner';

import { FormField } from '@/components/form-field';
import { Button } from '@/components/ui/button';
import { Command, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList } from '@/components/ui/command';
import { Input } from '@/components/ui/input';
import type { AiModel, AiProvider } from '@/types/evaluations';

interface Service {
    provider: AiProvider;
    base_url: string;
    api_key: string;
    /** The connection whose key is used if none was entered. */
    ai_connection_id: number | null;
}

interface Props {
    value: string;
    placeholder?: string;
    error?: string;
    service: Service;
    onChange: (model: string) => void;
    onRefuse: (errors: Record<string, string>) => void;
}

/** Picks a model from the ones that a key can use, so that nobody has to look up a name. */
export function ModelField({ value, placeholder, error, service, onChange, onRefuse }: Props) {
    const { response, processing, transform, post } = useHttp<Service, AiModel[]>(service);
    const isReady = service.provider === 'openai_compatible' ? service.base_url : service.api_key;

    transform(() => service);

    const load = async () => {
        try {
            await post('/ai-models', { onError: (errors) => onRefuse(errors as Record<string, string>) });
        } catch {
            toast.error('Daftar modelnya tidak bisa diambil. Coba lagi.');
        }
    };

    return (
        <div className="flex flex-col gap-2">
            <FormField
                id="model"
                label="Model"
                error={error}
                hint="Makin pintar modelnya, makin jeli temuannya."
                action={
                    <Button
                        type="button"
                        variant="ghost"
                        size="xs"
                        disabled={processing || (!isReady && service.ai_connection_id === null)}
                        onClick={load}
                    >
                        <IconList /> {processing ? 'Mengambil...' : 'Ambil daftarnya'}
                    </Button>
                }
            >
                <Input
                    id="model"
                    autoComplete="off"
                    placeholder={placeholder}
                    value={value}
                    aria-invalid={Boolean(error)}
                    onChange={(event) => onChange(event.target.value.trim())}
                />
            </FormField>
            {response && (
                <Command className="h-auto rounded-md border">
                    <CommandInput placeholder="Cari model..." />
                    <CommandList className="max-h-40">
                        <CommandEmpty>Tidak ada yang cocok.</CommandEmpty>
                        <CommandGroup>
                            {response.map(({ id, name }) => (
                                <CommandItem
                                    key={id}
                                    value={`${name} ${id}`}
                                    data-checked={id === value}
                                    onSelect={() => onChange(id)}
                                >
                                    <span className="truncate">{name}</span>
                                    {name !== id && (
                                        <span className="truncate text-xs text-foreground-light">{id}</span>
                                    )}
                                </CommandItem>
                            ))}
                        </CommandGroup>
                    </CommandList>
                </Command>
            )}
        </div>
    );
}
