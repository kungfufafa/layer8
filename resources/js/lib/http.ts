/** Something that wasn't accepted, such as a form that isn't filled in well or a message with a password. */
export class Refusal extends Error {}

export function readCookie(name: string) {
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
        throw refusalOf(await response.json());
    }

    if (!response.ok && response.type !== 'opaqueredirect') {
        throw failureOf(response.status);
    }

    return response;
}

interface Sending {
    /** How many of its bytes went so far. */
    onProgress: (sent: number) => void;
    /** Every byte went, and the server is still keeping it, which can no longer be stopped. */
    onSent: () => void;
    signal?: AbortSignal;
}

/** Sends a file as it is, and tells how far it got. */
export function upload(url: string, file: File, { onProgress, onSent, signal }: Sending) {
    return new Promise<void>((resolve, reject) => {
        const sending = new XMLHttpRequest();

        sending.open('POST', url);
        sending.setRequestHeader('Accept', 'application/json');
        sending.setRequestHeader('X-Requested-With', 'XMLHttpRequest');
        sending.setRequestHeader('X-XSRF-TOKEN', readCookie('XSRF-TOKEN'));
        sending.setRequestHeader('Content-Type', 'application/octet-stream');
        sending.upload.onprogress = (event) => onProgress(event.loaded);
        sending.upload.onload = onSent;
        sending.onload = () => {
            if (sending.status >= 200 && sending.status < 300) {
                resolve();
            } else if (sending.status === 422) {
                reject(refusalOf(JSON.parse(sending.responseText)));
            } else {
                reject(failureOf(sending.status));
            }
        };
        sending.onerror = () => reject(new Error('Koneksi ke Layer8 terputus. Coba unggah lagi.'));
        sending.onabort = () => reject(new DOMException('Unggahan dibatalkan.', 'AbortError'));
        signal?.addEventListener('abort', () => sending.abort());
        sending.send(file);
    });
}

function refusalOf({ errors }: { errors: Record<string, string[]> }) {
    return new Refusal([...new Set(Object.values(errors).flat())].join(' '));
}

function failureOf(status: number) {
    return new Error(
        status === 401 || status === 419
            ? 'Sesi login Anda sudah habis. Muat ulang halaman ini, lalu login lagi.'
            : 'Layer8 tidak bisa menjawab sekarang. Coba lagi sebentar lagi.',
    );
}
