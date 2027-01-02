import { Link, router, usePoll } from '@inertiajs/react';
import {
    IconCheck,
    IconChevronDown,
    IconCircleCheck,
    IconHistory,
    IconLoader2,
    IconPlus,
    IconSparkles,
} from '@tabler/icons-react';
import { useEffect, useState } from 'react';
import { toast } from 'sonner';

import { ConnectionForm } from '@/components/evaluations/connection-form';
import { ConnectionRow } from '@/components/evaluations/connection-row';
import { FindingCard } from '@/components/evaluations/finding-card';
import { Page, Section, Sections } from '@/components/page';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardFooter } from '@/components/ui/card';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { useConnecting } from '@/hooks/use-connecting';
import { useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { findingCategories, isRunning } from '@/lib/evaluations';
import { formatDateTime, severities } from '@/lib/inventory';
import { saveSuggestions, showOutcome } from '@/lib/proposals';
import type {
    AiConnection,
    DefaultModels,
    Evaluation,
    Finding,
    FindingCategory,
    Suggestion,
} from '@/types/evaluations';
import type { Item } from '@/types/inventory';

const severityOrder = Object.keys(severities);

interface Props {
    connections: AiConnection[];
    default_models: DefaultModels;
    evaluations: Evaluation[];
    /** The evaluation that the findings are from. */
    shown_id: number | null;
    findings: Finding[];
    /** The items that a finding can still change, by key. */
    items: Record<string, Item>;
}

export default function Index({ connections, default_models, evaluations, shown_id, findings, items }: Props) {
    const [isStarting, setIsStarting] = useState(false);
    const running = evaluations.some(isRunning);
    const { start: startPolling, stop } = usePoll(4000, {}, { autoStart: false });
    const { canEdit } = useRole();

    useEffect(() => {
        if (running) {
            startPolling();
        }

        return stop;
    }, [running]);

    const evaluate = ({ id }: AiConnection) =>
        router.post(
            '/evaluations',
            { ai_connection_id: id },
            {
                preserveScroll: true,
                preserveState: true,
                onStart: () => setIsStarting(true),
                onFinish: () => setIsStarting(false),
                onError: (errors) => toast.error(Object.values(errors).join(' ')),
            },
        );

    return (
        <Page
            icon={IconSparkles}
            title="Evaluasi AI"
            actions={
                canEdit &&
                connections.length > 0 && (
                    <StartButton
                        connections={connections}
                        isBusy={isStarting || running}
                        isRunning={running}
                        onStart={evaluate}
                    />
                )
            }
        >
            <Sections>
                {(connections.length > 0 || evaluations.length > 0) && (
                    <Section
                        title="Hasil"
                        description="AI membaca seluruh inventaris, lalu menunjukkan yang janggal. Datanya baru berubah kalau Anda klik Terapkan."
                    >
                        <LatestRun evaluations={evaluations} shownId={shown_id} />
                        {shown_id !== null && <Findings key={shown_id} findings={findings} items={items} />}
                    </Section>
                )}
                <Section
                    title="Koneksi AI"
                    description="Dipakai untuk evaluasi dan obrolan Tanya AI. Evaluasi mengirim seluruh isi inventaris ke layanan ini, termasuk catatan dan harga. Obrolan hanya mengirim pesan Anda dan data yang dicari untuk menjawabnya. Token, API key, dan cara akses tidak pernah ikut."
                >
                    <Connections connections={connections} defaultModels={default_models} />
                </Section>
            </Sections>
        </Page>
    );
}

interface StartButtonProps {
    connections: AiConnection[];
    isBusy: boolean;
    isRunning: boolean;
    onStart: (connection: AiConnection) => void;
}

function StartButton({ connections, isBusy, isRunning, onStart }: StartButtonProps) {
    const content = (
        <>
            {isRunning ? <IconLoader2 className="animate-spin" /> : <IconSparkles />}
            {isRunning ? 'Memeriksa...' : 'Evaluasi sekarang'}
        </>
    );

    if (connections.length === 1) {
        return (
            <Button size="sm" disabled={isBusy} onClick={() => onStart(connections[0])}>
                {content}
            </Button>
        );
    }

    return (
        <DropdownMenu>
            <DropdownMenuTrigger render={<Button size="sm" disabled={isBusy} />}>
                {content} <IconChevronDown />
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end" className="w-auto">
                {connections.map((connection) => (
                    <DropdownMenuItem key={connection.id} onClick={() => onStart(connection)}>
                        {connection.name}
                        <span className="text-xs text-muted-foreground">{connection.model}</span>
                    </DropdownMenuItem>
                ))}
            </DropdownMenuContent>
        </DropdownMenu>
    );
}

const tokenFormat = new Intl.NumberFormat('id');

function LatestRun({ evaluations, shownId }: { evaluations: Evaluation[]; shownId: number | null }) {
    const [latest] = evaluations;
    const shown = evaluations.find(({ id }) => id === shownId);
    const answered = evaluations.filter(({ status }) => status === 'succeeded');

    if (!latest) {
        return (
            <Card>
                <CardContent className="text-center text-muted-foreground">
                    Belum pernah dievaluasi. Klik “Evaluasi sekarang” untuk mulai.
                </CardContent>
            </Card>
        );
    }

    return (
        <Card>
            {isRunning(latest) && (
                <CardContent className="flex items-center gap-2 text-muted-foreground not-last:border-b">
                    <IconLoader2 className="size-4 shrink-0 animate-spin" />
                    {latest.model} sedang memeriksa. Biasanya beberapa menit, dan halaman ini boleh ditinggal.
                </CardContent>
            )}
            {!isRunning(latest) && latest.status !== 'succeeded' && (
                <CardContent className="flex flex-col gap-1 not-last:border-b">
                    <p className="font-medium text-destructive">Evaluasi terakhir gagal</p>
                    <p className="wrap-anywhere text-muted-foreground">
                        {latest.failure ?? 'Terhenti sebelum selesai.'}
                    </p>
                    <p className="text-xs text-foreground-light">
                        {latest.model} · {formatDateTime(latest.started_at)}
                    </p>
                </CardContent>
            )}
            {shown && (
                <CardContent className="flex flex-col gap-2">
                    <p className="wrap-anywhere whitespace-pre-line">{shown.summary}</p>
                    <p className="text-xs text-foreground-light">
                        {[
                            shown.model,
                            formatDateTime(shown.started_at),
                            shown.input_tokens !== null &&
                                shown.output_tokens !== null &&
                                `${tokenFormat.format(shown.input_tokens)} token dibaca, ${tokenFormat.format(shown.output_tokens)} ditulis`,
                        ]
                            .filter(Boolean)
                            .join(' · ')}
                    </p>
                </CardContent>
            )}
            {shown && answered.length > 1 && (
                <CardFooter className="px-2 py-1.5">
                    <DropdownMenu>
                        <DropdownMenuTrigger render={<Button variant="ghost" size="sm" />}>
                            <IconHistory /> Evaluasi lain <IconChevronDown />
                        </DropdownMenuTrigger>
                        <DropdownMenuContent className="w-auto">
                            {answered.map(({ id, model, started_at }) => (
                                <DropdownMenuItem
                                    key={id}
                                    render={<Link href={`/evaluations?evaluation=${id}`} preserveScroll />}
                                >
                                    {formatDateTime(started_at)}
                                    <span className="text-xs text-muted-foreground">{model}</span>
                                    {id === shown.id && <IconCheck className="ml-auto" />}
                                </DropdownMenuItem>
                            ))}
                        </DropdownMenuContent>
                    </DropdownMenu>
                </CardFooter>
            )}
        </Card>
    );
}

type Shown = FindingCategory | 'all' | 'dismissed';

function Findings({ findings, items }: { findings: Finding[]; items: Record<string, Item> }) {
    const { scope, includes } = useScope();
    const [shown, setShown] = useState<Shown>('all');
    const [isSaving, setIsSaving] = useState(false);

    const inScope = findings
        .filter(({ entities }) => !scope || entities.some(includes))
        .toSorted((a, b) => severityOrder.indexOf(a.severity) - severityOrder.indexOf(b.severity));
    const open = inScope.filter(({ dismissed_at }) => !dismissed_at);
    const dismissed = inScope.filter(({ dismissed_at }) => dismissed_at);
    const inTab = (tab: Shown) =>
        tab === 'dismissed' ? dismissed : open.filter(({ category }) => tab === 'all' || category === tab);
    const categories = (Object.keys(findingCategories) as FindingCategory[]).filter((tab) => inTab(tab).length > 0);
    const isEmptied = shown !== 'all' && inTab(shown).length === 0;
    const active = isEmptied ? 'all' : shown;

    const save = async (suggestions: Suggestion[]) => {
        setIsSaving(true);
        const outcome = await saveSuggestions(suggestions, items);

        router.reload({
            onFinish: () => {
                showOutcome(outcome);
                setIsSaving(false);
            },
        });
    };

    if (inScope.length === 0) {
        return (
            <Card>
                <CardContent className="flex flex-col items-center gap-1 text-center">
                    <IconCircleCheck className="size-6 text-tag-green-foreground" />
                    <p className="text-muted-foreground">
                        {scope ? `Tidak ada temuan untuk ${scope.label}.` : 'Tidak ada temuan. Datanya sudah rapi.'}
                    </p>
                </CardContent>
            </Card>
        );
    }

    return (
        <div className="flex min-w-0 flex-col gap-3">
            <Tabs value={active} onValueChange={(tab) => setShown(tab as Shown)}>
                <TabsList className="max-w-full justify-start overflow-x-auto">
                    <TabsTrigger value="all">
                        Semua <span className="text-foreground-light">{open.length}</span>
                    </TabsTrigger>
                    {categories.map((category) => (
                        <TabsTrigger key={category} value={category}>
                            {findingCategories[category]}
                            <span className="text-foreground-light">{inTab(category).length}</span>
                        </TabsTrigger>
                    ))}
                    {dismissed.length > 0 && (
                        <TabsTrigger value="dismissed">
                            Diabaikan <span className="text-foreground-light">{dismissed.length}</span>
                        </TabsTrigger>
                    )}
                </TabsList>
            </Tabs>
            {inTab(active).length > 0 ? (
                <ul className="flex flex-col gap-3">
                    {inTab(active).map((finding) => (
                        <FindingCard key={finding.id} finding={finding} isSaving={isSaving} onSave={save} />
                    ))}
                </ul>
            ) : (
                <p className="py-4 text-center text-muted-foreground">Semua temuan sudah diabaikan.</p>
            )}
        </div>
    );
}

function Connections({ connections, defaultModels }: { connections: AiConnection[]; defaultModels: DefaultModels }) {
    const [isAdding, setIsAdding, finish] = useConnecting('ai');
    const { isAdmin } = useRole();

    return (
        <Card>
            <CardContent className="p-0">
                {connections.length > 0 ? (
                    <ul className="divide-y">
                        {connections.map((connection) => (
                            <ConnectionRow
                                key={connection.id}
                                connection={connection}
                                connections={connections}
                                defaultModels={defaultModels}
                            />
                        ))}
                    </ul>
                ) : (
                    <p className="px-4 py-2.5 text-muted-foreground">
                        Pakai API key Anda sendiri dari Anthropic, Gemini, atau layanan yang kompatibel dengan OpenAI.
                    </p>
                )}
            </CardContent>
            {isAdmin && (
                <CardFooter className="px-2 py-1.5">
                    <Button variant="ghost" size="sm" onClick={() => setIsAdding(true)}>
                        <IconPlus /> Hubungkan AI
                    </Button>
                </CardFooter>
            )}
            {isAdding && (
                <ConnectionForm
                    connections={connections}
                    defaultModels={defaultModels}
                    onClose={() => setIsAdding(false)}
                    onSaved={finish}
                />
            )}
        </Card>
    );
}
