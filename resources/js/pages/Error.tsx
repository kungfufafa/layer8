interface Props {
    error: {
        status: number;
        message: string;
    };
}

const messages: Record<number, string> = {
    403: 'Tidak diizinkan.',
    404: 'Halamannya hilang.',
    419: 'Halaman kedaluwarsa. Muat ulang lalu coba lagi.',
    429: 'Terlalu banyak percobaan. Tunggu sebentar.',
    500: 'Terjadi kesalahan.',
    503: 'Layanan sedang tidak tersedia.',
};

export default function Error({ error }: Props) {
    return (
        <div className="flex min-h-screen items-center justify-center bg-background px-6">
            <main className="flex items-center gap-4 text-muted-foreground">
                <span className="border-r pr-4 text-lg font-medium text-foreground">{error.status}</span>
                <p className="text-sm">{messages[error.status] ?? error.message}</p>
            </main>
        </div>
    );
}
