import { Link, usePage } from '@inertiajs/react';
import { IconDownload, IconRoute, IconSitemap } from '@tabler/icons-react';
import { ReactFlowProvider, useReactFlow } from '@xyflow/react';
import { useEffect, useMemo, useState } from 'react';
import { toast } from 'sonner';

import { Empty, Page, Toolbar } from '@/components/page';
import { TopologyCanvas } from '@/components/topology/canvas';
import { downloadMermaid, downloadPicture } from '@/components/topology/export';
import { FocusPicker } from '@/components/topology/focus-picker';
import { LayerPicker } from '@/components/topology/layer-picker';
import { TopologyLegend } from '@/components/topology/legend';
import { filterProblemView } from '@/components/topology/problem-view';
import { Button } from '@/components/ui/button';
import { useRole } from '@/hooks/use-role';
import { useScope } from '@/hooks/use-scope';
import { focusOfUrl, useTopology } from '@/hooks/use-topology';
import { keyOf } from '@/lib/inventory';
import { hrefOf } from '@/lib/navigation';
import { arrange, type Layout } from '@/lib/topology-layout';
import type { Listing } from '@/types/inventory';
import type { TopologyItem, TopologyLayer, TopologyView } from '@/types/topology';

export default function Index() {
    const { scope } = useScope();
    const [hidden, setHidden] = useState<TopologyLayer[]>([]);

    return (
        <ReactFlowProvider>
            <Topology
                key={scope ? keyOf(scope) : 'everything'}
                scope={scope}
                hidden={hidden}
                onHiddenChange={setHidden}
            />
        </ReactFlowProvider>
    );
}

interface Props {
    scope: Listing | undefined;
    hidden: TopologyLayer[];
    onHiddenChange: (hidden: TopologyLayer[]) => void;
}

function detailOf(view: TopologyView, focus: ReturnType<typeof useTopology>['focus']) {
    if (!focus) {
        return null;
    }

    if ('subdomain' in focus) {
        const item = view.items.find((entry) => entry.entityType === 'subdomain' && entry.entityId === focus.subdomain);

        return item?.entityType && item.entityId !== null
            ? hrefOf({ entity_type: item.entityType, id: item.entityId })
            : hrefOf({ entity_type: 'subdomain', id: focus.subdomain });
    }

    return focus.node.entityType && focus.node.entityId !== null
        ? hrefOf({ entity_type: focus.node.entityType, id: focus.node.entityId })
        : null;
}

function Topology({ scope, hidden, onHiddenChange }: Props) {
    const { canEdit } = useRole();
    const { getNodes, getNodesBounds } = useReactFlow();
    const { url } = usePage();
    const [initialFocus] = useState(() => focusOfUrl(url));
    const { drawing, hasFailed, query, focus, retry, toggle, focusOn, clearFocus } = useTopology(
        scope ? keyOf(scope) : null,
        hidden,
        initialFocus,
    );
    const [problemsOnly, setProblemsOnly] = useState(false);
    const [problemLayout, setProblemLayout] = useState<Layout | null>(null);
    const subdomains = drawing?.view.subdomains ?? [];
    const isEmpty = drawing !== null && subdomains.length === 0;
    const problemView = useMemo(
        () => (drawing && problemsOnly ? filterProblemView(drawing.view) : null),
        [drawing, problemsOnly],
    );
    const shownView = problemView ?? drawing?.view ?? null;
    const shownLayout = problemsOnly ? problemLayout : (drawing?.layout ?? null);
    const hasNoProblems = problemsOnly && problemView !== null && problemView.items.length === 0;
    const detailHref = drawing && focus ? detailOf(drawing.view, focus) : null;

    useEffect(() => {
        if (!problemView || problemView.items.length === 0) {
            setProblemLayout(null);
            return;
        }

        let cancelled = false;

        void arrange(problemView).then((layout) => {
            if (!cancelled) {
                setProblemLayout(layout);
            }
        });

        return () => {
            cancelled = true;
        };
    }, [problemView]);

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
            onClosePanel={focus ? clearFocus : undefined}
        >
            <Toolbar label={scope ? scope.label : 'Semua'}>
                {drawing && !isEmpty && (
                    <>
                        <div className="flex min-w-0 flex-wrap items-center gap-1 md:ml-2">
                            <FocusPicker
                                subdomains={subdomains}
                                focus={focus}
                                onFocus={(subdomain) => focusOn({ subdomain })}
                                onClear={clearFocus}
                            />
                            <LayerPicker hidden={hidden} onChange={onHiddenChange} />
                            <Button
                                variant={problemsOnly ? 'default' : 'outline'}
                                size="sm"
                                aria-pressed={problemsOnly}
                                onClick={() => setProblemsOnly((current) => !current)}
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
                                    <Button variant="ghost" size="sm" onClick={clearFocus}>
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
                {drawing && !isEmpty && shownView && shownLayout && !hasNoProblems && (
                    <TopologyCanvas
                        view={shownView}
                        layout={shownLayout}
                        onToggle={toggle}
                        onFocus={focusOnItem}
                        onClear={clearFocus}
                    />
                )}
                {drawing && !isEmpty && problemsOnly && !hasNoProblems && !shownLayout && (
                    <Empty>
                        <p>Memuat peta...</p>
                    </Empty>
                )}
                {hasNoProblems && (
                    <Empty>
                        <p>Tidak ada jalur yang bermasalah.</p>
                        <Button variant="outline" onClick={() => setProblemsOnly(false)}>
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
