import inertia from '@inertiajs/vite';
import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import laravel from 'laravel-vite-plugin';
import icons from 'unplugin-icons/vite';
import { defineConfig, lazyPlugins } from 'vite-plus';

export default defineConfig(({ isSsrBuild, mode }) => ({
    lint: {
        ignorePatterns: ['public/**', 'bootstrap/ssr/**', 'storage/**', 'target/**'],
        options: { denyWarnings: true, typeAware: true, typeCheck: true },
    },
    fmt: {
        printWidth: 120,
        tabWidth: 4,
        singleQuote: true,
        ignorePatterns: ['**/*.md', 'resources/views/**'],
    },
    plugins: lazyPlugins(() => [
        // It serves the app, which tests don't need, and refuses to run in CI. Tests get its alias below.
        mode !== 'test' &&
            laravel({
                input: 'resources/js/app.tsx',
                refresh: ['resources/views/**'],
                detectTls: false,
            }),
        inertia(),
        react(),
        tailwindcss(),
        icons({ compiler: 'jsx', jsx: 'react' }),
    ]),
    ssr: isSsrBuild ? { noExternal: true } : undefined,
    test: {
        include: ['resources/js/**/*.test.{ts,tsx}'],
        environment: 'jsdom',
        alias: { '@': '/resources/js' },
    },
    server: {
        host: 'localhost',
        watch: { ignored: ['**/storage/**', '**/target/**'] },
    },
}));
