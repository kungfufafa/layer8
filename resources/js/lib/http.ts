/** Something that wasn't accepted, such as a form that isn't filled in well or a message with a password. */
export class Refusal extends Error {}

function readCookie(name: string) {
    const cookie = document.cookie.split('; ').find((part) => part.startsWith(`${name}=`));

    return cookie ? decodeURIComponent(cookie.slice(name.length + 1)) : '';
}

/** Sends something that goes on when someone visits another page, which stops the requests of Inertia. */
export async function request(method: string, url: string, body?: object, signal?: AbortSignal) {
    // Without the first two headers, the server takes this for a page and goes back to it after the next save...
    const response = await fetch(url, {
        method,
        headers: {
            Accept: 'application/json',
            'X-Requested-With': 'XMLHttpRequest',
            'X-XSRF-TOKEN': readCookie('XSRF-TOKEN'),
            ...(body && { 'Content-Type': 'application/json' }),
        },
        body: body && JSON.stringify(body),
        // After a save, the server sends everyone back to their page...
        redirect: 'manual',
        signal,
    });

    if (response.status === 422) {
        const { errors } = (await response.json()) as { errors: Record<string, string[]> };

        throw new Refusal([...new Set(Object.values(errors).flat())].join(' '));
    }

    if (!response.ok && response.type !== 'opaqueredirect') {
        throw new Error(
            response.status === 401 || response.status === 419
                ? 'Sesi login Anda sudah habis. Muat ulang halaman ini, lalu login lagi.'
                : 'Layer8 tidak bisa menjawab sekarang. Coba lagi sebentar lagi.',
        );
    }

    return response;
}
