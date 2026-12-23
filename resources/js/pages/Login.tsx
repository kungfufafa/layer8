import { Head, useForm } from '@inertiajs/react';
import { IconSearch } from '@tabler/icons-react';
import type { SubmitEvent } from 'react';

import { PasswordInput } from '@/components/password-input';
import { Badge } from '@/components/ui/badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { entities } from '@/lib/entities';
import { pageGroups } from '@/lib/navigation';

export default function Login() {
    const { data, setData, errors, processing, post, reset } = useForm({ email: '', password: '', remember: false });

    const logIn = (event: SubmitEvent<HTMLFormElement>) => {
        event.preventDefault();
        post('/login', { onFinish: () => reset('password') });
    };

    return (
        <main className="relative flex min-h-svh items-center justify-center bg-background">
            <Head title="Masuk - Layer8" />
            <AppPreview />
            <div className="absolute inset-0 bg-overlay max-md:hidden" />
            <form
                noValidate
                onSubmit={logIn}
                className="relative flex w-full max-w-[400px] flex-col items-center rounded-xl bg-background px-10 py-12 md:shadow-xl"
            >
                <span className="flex size-12 items-center justify-center rounded-lg bg-foreground text-xl font-semibold text-background">
                    8
                </span>
                <h1 className="mt-6 mb-8 text-lg font-semibold">Masuk ke Layer8</h1>
                <div className="flex w-full max-w-64 flex-col gap-3">
                    <div>
                        <Input
                            id="email"
                            type="email"
                            aria-label="Email"
                            placeholder="Email"
                            autoFocus
                            autoComplete="username"
                            value={data.email}
                            aria-invalid={Boolean(errors.email)}
                            onChange={(event) => setData('email', event.target.value)}
                        />
                        {errors.email && <p className="mt-1.5 text-xs text-destructive">{errors.email}</p>}
                    </div>
                    <div>
                        <PasswordInput
                            id="password"
                            aria-label="Password"
                            placeholder="Password"
                            autoComplete="current-password"
                            value={data.password}
                            aria-invalid={Boolean(errors.password)}
                            onChange={(event) => setData('password', event.target.value)}
                        />
                        {errors.password && <p className="mt-1.5 text-xs text-destructive">{errors.password}</p>}
                    </div>
                    <label className="flex w-fit cursor-pointer items-center gap-2 text-muted-foreground">
                        <Checkbox checked={data.remember} onCheckedChange={(checked) => setData('remember', checked)} />
                        Ingat saya di perangkat ini
                    </label>
                    <Button
                        type="submit"
                        className="mt-1 bg-foreground text-background hover:bg-foreground/85 active:bg-foreground/75"
                        disabled={processing}
                    >
                        Masuk
                    </Button>
                </div>
            </form>
        </main>
    );
}

const domains = ['example.com', 'example.net', 'example.org', 'toko.example', 'kantor.example'];
const subdomains = ['app', 'api', 'www', 'blog', 'mail'].flatMap((name) => domains.map((domain) => [name, domain]));

/** What the app looks like inside, filled with made-up names, as a backdrop. */
function AppPreview() {
    const { icon: SubdomainIcon } = entities.subdomain;
    const { icon: DomainIcon } = entities.domain;

    return (
        <div
            aria-hidden
            className="absolute inset-0 flex overflow-hidden bg-sidebar pr-3 pb-3 font-medium text-foreground-secondary select-none max-md:hidden"
        >
            <div className="w-55 shrink-0 p-2">
                <p className="flex h-8 items-center gap-2 px-1 text-foreground">
                    <span className="flex size-4 items-center justify-center rounded-xs bg-foreground text-2xs font-semibold text-background">
                        8
                    </span>
                    Layer8
                </p>
                <p className="mt-3 flex h-7 items-center gap-2 px-1">
                    <IconSearch className="size-4" /> Cari
                </p>
                {pageGroups.map(({ label, pages }) => (
                    <div key={label} className="mt-3 flex flex-col gap-0.5">
                        <p className="px-1 text-xs text-foreground-light">{label}</p>
                        {pages.map(({ label: page, href, icon: Icon }) => (
                            <p key={href} className="flex h-7 items-center gap-2 px-1">
                                <Icon className="size-4" /> {page}
                            </p>
                        ))}
                    </div>
                ))}
            </div>
            <div className="flex min-w-0 flex-1 flex-col">
                <p className="flex h-12 shrink-0 items-center gap-2 text-foreground">
                    <SubdomainIcon className="size-4 text-foreground-secondary" /> Subdomain
                </p>
                <div className="min-h-0 flex-1 overflow-hidden rounded-lg border bg-background">
                    <p className="flex h-10 items-center border-b border-border-light px-3">Semua</p>
                    <Table>
                        <TableHeader>
                            <TableRow>
                                <TableHead>Subdomain</TableHead>
                                <TableHead>Domain</TableHead>
                                <TableHead>Jalur</TableHead>
                                <TableHead>Status</TableHead>
                            </TableRow>
                        </TableHeader>
                        <TableBody>
                            {subdomains.map(([name, domain]) => (
                                <TableRow key={`${name}.${domain}`}>
                                    <TableCell>
                                        <Badge variant="secondary">
                                            <SubdomainIcon /> {name}.{domain}
                                        </Badge>
                                    </TableCell>
                                    <TableCell>
                                        <Badge variant="secondary">
                                            <DomainIcon /> {domain}
                                        </Badge>
                                    </TableCell>
                                    <TableCell>
                                        <Badge variant="green">Lengkap</Badge>
                                    </TableCell>
                                    <TableCell>
                                        <Badge variant="green">Aktif</Badge>
                                    </TableCell>
                                </TableRow>
                            ))}
                        </TableBody>
                    </Table>
                </div>
            </div>
        </div>
    );
}
