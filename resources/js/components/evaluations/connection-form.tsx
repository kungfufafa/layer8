import { useForm } from '@inertiajs/react';
import { IconExternalLink } from '@tabler/icons-react';
import type { SubmitEvent } from 'react';

import { ModelField } from '@/components/evaluations/model-field';
import { Choice, FormField } from '@/components/form-field';
import { PasswordInput } from '@/components/password-input';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from '@/components/ui/dialog';
import { Input } from '@/components/ui/input';
import { aiProviders } from '@/lib/evaluations';
import { suggestName } from '@/lib/inventory';
import type { AiConnection, AiProvider, DefaultModels } from '@/types/evaluations';

const choices = Object.fromEntries(Object.entries(aiProviders).map(([provider, { label }]) => [provider, label]));

interface Props {
    /** The connection to change, or nothing to add one. */
    connection?: AiConnection;
    connections: AiConnection[];
    defaultModels: DefaultModels;
    onClose: () => void;
    /** Once it was saved, which closes the form when nothing else is given. */
    onSaved?: () => void;
}

export function ConnectionForm({ connection, connections, defaultModels, onClose, onSaved = onClose }: Props) {
    const { data, setData, post, put, processing, errors, setError, clearErrors } = useForm(() => ({
        name: connection?.name ?? suggestName(aiProviders.anthropic.name, connections),
        provider: connection?.provider ?? ('anthropic' as AiProvider),
        base_url: connection?.base_url ?? '',
        model: connection?.model ?? defaultModels.anthropic ?? '',
        api_key: '',
        runs_weekly: connection?.runs_weekly ?? false,
    }));
    const { keyUrl } = aiProviders[data.provider];
    const isCompatible = data.provider === 'openai_compatible';
    const keepsKey = connection?.has_key && connection.provider === data.provider;

    const changeProvider = (provider: AiProvider) => {
        clearErrors();
        setData((current) => ({
            ...current,
            provider,
            model: provider === connection?.provider ? connection.model : (defaultModels[provider] ?? ''),
            name:
                current.name === suggestName(aiProviders[current.provider].name, connections)
                    ? suggestName(aiProviders[provider].name, connections)
                    : current.name,
        }));
    };

    const save = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        const options = { preserveScroll: true, onSuccess: onSaved };

        if (connection) {
            put(`/ai-connections/${connection.id}`, options);
        } else {
            post('/ai-connections', options);
        }
    };

    return (
        <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
            <DialogContent showCloseButton={false}>
                <DialogHeader>
                    <DialogTitle>{connection ? `Ubah ${connection.name}` : 'Hubungkan AI'}</DialogTitle>
                    <DialogDescription>
                        API key disimpan terenkripsi di database dan tidak ditampilkan lagi.
                    </DialogDescription>
                </DialogHeader>
                <form noValidate onSubmit={save} className="flex min-w-0 flex-col gap-4">
                    <FormField id="provider" label="Layanan" error={errors.provider}>
                        <Choice
                            id="provider"
                            value={data.provider}
                            choices={choices}
                            onChange={(provider) => changeProvider(provider as AiProvider)}
                        />
                    </FormField>
                    <FormField id="name" label="Nama" error={errors.name}>
                        <Input
                            id="name"
                            autoComplete="off"
                            value={data.name}
                            aria-invalid={Boolean(errors.name)}
                            onChange={(event) => setData('name', event.target.value)}
                        />
                    </FormField>
                    {isCompatible && (
                        <FormField
                            id="base_url"
                            label="Alamat API"
                            hint="Contoh lain: https://openrouter.ai/api/v1, atau http://192.168.1.5:11434/v1 untuk Ollama di jaringan sendiri."
                            error={errors.base_url}
                        >
                            <Input
                                id="base_url"
                                autoComplete="off"
                                placeholder="https://api.openai.com/v1"
                                value={data.base_url}
                                aria-invalid={Boolean(errors.base_url)}
                                onChange={(event) => {
                                    clearErrors('base_url');
                                    setData('base_url', event.target.value.trim());
                                }}
                            />
                        </FormField>
                    )}
                    <FormField
                        id="api_key"
                        label="API key"
                        hint={
                            keepsKey
                                ? 'Kosongkan kalau API key-nya tidak diganti.'
                                : isCompatible && 'Boleh kosong kalau layanannya tidak memintanya.'
                        }
                        error={errors.api_key ?? (isCompatible ? undefined : errors.base_url)}
                        action={
                            keyUrl && (
                                <a
                                    href={keyUrl}
                                    target="_blank"
                                    rel="noreferrer"
                                    className="inline-flex items-center gap-0.5 text-xs text-primary hover:underline"
                                >
                                    Buat API key <IconExternalLink className="size-3.5" />
                                </a>
                            )
                        }
                    >
                        <PasswordInput
                            id="api_key"
                            autoComplete="off"
                            placeholder={keepsKey ? 'Tidak berubah' : undefined}
                            value={data.api_key}
                            aria-invalid={Boolean(errors.api_key)}
                            onChange={(event) => {
                                clearErrors('api_key', 'base_url');
                                setData('api_key', event.target.value.trim());
                            }}
                        />
                    </FormField>
                    <ModelField
                        // The models belong to the service and key that were entered.
                        key={`${data.provider} ${data.base_url} ${data.api_key}`}
                        value={data.model}
                        placeholder={defaultModels[data.provider]}
                        error={errors.model}
                        service={{
                            provider: data.provider,
                            base_url: data.base_url,
                            api_key: data.api_key,
                            ai_connection_id: connection?.id ?? null,
                        }}
                        onChange={(model) => {
                            clearErrors('model');
                            setData('model', model);
                        }}
                        onRefuse={setError}
                    />
                    <label className="flex items-start gap-2">
                        <Checkbox
                            className="mt-0.5"
                            checked={data.runs_weekly}
                            onCheckedChange={(runs_weekly) => setData('runs_weekly', runs_weekly)}
                        />
                        <span>
                            Evaluasi otomatis tiap Senin pagi
                            <span className="block text-xs text-foreground-light">
                                Supaya datanya tidak basi. Tiap evaluasi memakai saldo API Anda.
                            </span>
                        </span>
                    </label>
                    <DialogFooter>
                        <Button type="button" variant="outline" onClick={onClose}>
                            Batal
                        </Button>
                        <Button type="submit" disabled={processing}>
                            {processing ? 'Mencoba...' : 'Simpan'}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
