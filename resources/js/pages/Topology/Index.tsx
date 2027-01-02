import { Link, usePage } from '@inertiajs/react';
import { IconDownload, IconRoute, IconSitemap } from '@tabler/icons-react';
import { ReactFlowProvider, useReactFlow } from '@xyflow/react';
import { useState } from 'react';
import { toast } from 'sonner';

import { ConnectHint } from '@/components/connect-hint';
import { Empty, Page, Toolbar } from '@/components/page';
import { TopologyCanvas } from '@/components/topology/canvas';
import { downloadMermaid, downloadPicture } from '@/components/topology/export';
import { FocusPicker } from '@/components/topology/focus-picker';
import { LayerPicker } from '@/components/topology/layer-picker';
import { TopologyLegend } from '@/components/topology/legend';
import { Button } from '@/components/ui/button';
import { useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { focusOfUrl, useTopology } from '@/hooks/use-topology';
import { keyOf } from '@/lib/inventory';
import { hrefOf } from '@/lib/navigation';
import type { Listing } from '@/types/inventory';
import type { TopologyItem, TopologyLayer, TopologyView } from '@/types/topology';

export default function Index() {
    const { scope } = useScope();
    const { url } = usePage();
    const [hidden, setHidden] = useState<TopologyLayer[]>([]);
    const [problemsOnly, setProblemsOnly] = useState(false);
    const scopeKey = scope ? keyOf(scope) : 'everything';
    const [held, setHeld] = useState(() => ({ scope: scopeKey, focus: focusOfUrl(url) }));
    let initialFocus = held.focus;

    if (held.scope !== scopeKey) {
        initialFocus = null;
        setHeld({ scope: scopeKey, focus: null });
    }

    return (
        <ReactFlowProvider>
            <Topology
                key={scopeKey}
                scope={scope}
                hidden={hidden}
                onHiddenChange={setHidden}
                problemsOnly={problemsOnly}
                onProblemsOnlyChange={setProblemsOnly}
                initialFocus={initialFocus}
                onClearUrlFocus={() => setHeld((current) => ({ ...current, focus: null }))}
            />
        </ReactFlowProvider>
    );
}

interface Props {
    scope: Listing | undefined;
    hidden: TopologyLayer[];
    onHiddenChange: (hidden: TopologyLayer[]) => void;
    problemsOnly: boolean;
    onProblemsOnlyChange: (problemsOnly: boolean) => void;
    initialFocus: ReturnType<typeof focusOfUrl>;
    onClearUrlFocus: () => void;
}

function detailOf(view: TopologyView, focus: ReturnType<typeof useTopology>['focus']) {
    if (!focus || view.focus === null) {
        return null;
    }

    if ('subdomain' in focus) {
        return view.subdomains.some(({ id }) => id === focus.subdomain)
            ? hrefOf({ entity_type: 'subdomain', id: focus.subdomain })
            : null;
    }

    return focus.node.entityType && focus.node.entityId !== null
        ? hrefOf({ entity_type: focus.node.entityType, id: focus.node.entityId })
        : null;
}

function Topology({
    scope,
    hidden,
    onHiddenChange,
    problemsOnly,
    onProblemsOnlyChange,
    initialFocus,
    onClearUrlFocus,
}: Props) {
    const { canEdit } = useRole();
    const { getNodes, getNodesBounds } = useReactFlow();
    const { drawing, hasFailed, query, focus, retry, toggle, focusOn, clearFocus } = useTopology(
        scope ? keyOf(scope) : null,
        hidden,
        initialFocus,
        problemsOnly,
    );
    const subdomains = drawing?.view.subdomains ?? [];
    const isEmpty = drawing !== null && subdomains.length === 0;
    const hasNoProblems = problemsOnly && drawing !== null && drawing.view.items.length === 0;
    const detailHref = drawing && focus ? detailOf(drawing.view, focus) : null;

    const clear = () => {
        onClearUrlFocus();
        clearFocus();
    };

    const focusOnItem = (item: TopologyItem) => {
        const subdomain = item.layer === 'dns' && subdomains.find(({ host }) => host === item.title);

        focusOn(subdomain ? { subdomain: subdomain.id } : { node: item });
    };

    const download = async (format: 'png' | 'svg' | 'mermaid') => {
        try {
            await (format === 'mermaid' ? downloadMermaid(query) : downloadPicture(format, getNodesBounds(getNodes())));
        } catch {
            toast.error('Peta gagal diunduh. Coba lagi.');
        }
    };

    return (
        <Page
            icon={IconSitemap}
            title="Topologi"
            actions={
                canEdit && (
                    <Button size="sm" nativeButton={false} render={<Link href="/paths/create" />}>
                        <IconRoute /> Tambah jalur
                    </Button>
                )
            }
            onClosePanel={focus ? clear : undefined}
        >
            <Toolbar label={scope ? scope.label : 'Semua'}>
                {drawing && !isEmpty && (
                    <>
                        <div className="flex min-w-0 flex-wrap items-center gap-1 md:ml-2">
                            <FocusPicker
                                subdomains={subdomains}
                                focus={focus}
                                onFocus={(subdomain) => focusOn({ subdomain })}
                                onClear={clear}
                            />
                            <LayerPicker hidden={hidden} onChange={onHiddenChange} />
                            <Button
                                variant={problemsOnly ? 'default' : 'outline'}
                                size="sm"
                                aria-pressed={problemsOnly}
                                onClick={() => onProblemsOnlyChange(!problemsOnly)}
                            >
                                Hanya bermasalah
                            </Button>
                            {focus && (
                                <>
                                    {detailHref && (
                                        <Button
                                            variant="outline"
                                            size="sm"
                                            nativeButton={false}
                                            render={<Link href={detailHref} />}
                                        >
                                            Buka detail
                                        </Button>
                                    )}
                                    <Button variant="ghost" size="sm" onClick={clear}>
                                        Tampilkan semua
                                    </Button>
                                </>
                            )}
                        </div>
                        <div className="flex flex-wrap items-center gap-1 md:ml-auto">
                            <TopologyLegend />
                            <Button variant="outline" size="sm" onClick={() => download('png')}>
                                <IconDownload /> PNG
                            </Button>
                            <Button variant="outline" size="sm" onClick={() => download('svg')}>
                                <IconDownload /> SVG
                            </Button>
                            <Button variant="outline" size="sm" onClick={() => download('mermaid')}>
                                <IconDownload /> Mermaid
                            </Button>
                        </div>
                    </>
                )}
            </Toolbar>
            <div className="min-h-0 flex-1 border-t border-border-light">
                {drawing && !isEmpty && !hasNoProblems && (
                    <TopologyCanvas
                        view={drawing.view}
                        layout={drawing.layout}
                        onToggle={toggle}
                        onFocus={focusOnItem}
                        onClear={clear}
                    />
                )}
                {hasNoProblems && (
                    <Empty>
                        <p>Tidak ada jalur yang bermasalah.</p>
                        <Button variant="outline" onClick={() => onProblemsOnlyChange(false)}>
                            Tampilkan semua
                        </Button>
                    </Empty>
                )}
                {isEmpty && (
                    <Empty>
                        <p>
                            {!scope
                                ? 'Belum ada subdomain.'
                                : scope.entity_type === 'client'
                                  ? 'Tidak ada subdomain untuk klien ini.'
                                  : 'Tidak ada subdomain di project ini.'}
                        </p>
                        <Link href="/subdomains" className="text-primary hover:underline">
                            Buka daftar subdomain
                        </Link>
                        {!scope && <ConnectHint source="account" />}
                    </Empty>
                )}
                {!drawing && (
                    <Empty>
                        {hasFailed ? (
                            <Button variant="outline" onClick={retry}>
                                Muat ulang peta
                            </Button>
                        ) : (
                            <p>Memuat peta...</p>
                        )}
                    </Empty>
                )}
            </div>
        </Page>
    );
}
