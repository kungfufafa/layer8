use app::support::csv::{self, Line, MAX_ROWS};
use laravel::testing::prelude::*;

fn cells(line: &Line) -> Vec<&str> {
    line.cells.iter().map(String::as_str).collect()
}

#[test]
fn reads_what_excel_writes_with_semicolons_a_byte_order_mark_and_windows_line_ends() {
    let file = "\u{feff}Alamat IP;Catatan;Tag\r\n10.0.0.1;\"rak 2; baris \"\"atas\"\"\r\ndekat pintu\";a\r\n\r\n10.0.0.2;;b\r\n";

    let table = csv::read(file.as_bytes()).unwrap();

    assert_eq!(table.header, ["Alamat IP", "Catatan", "Tag"]);
    assert_eq!(table.rows.len(), 2);
    assert_eq!(table.rows[0].number, 2);
    assert_eq!(
        cells(&table.rows[0]),
        ["10.0.0.1", "rak 2; baris \"atas\"\ndekat pintu", "a"]
    );
    assert_eq!(table.rows[1].number, 5);
    assert_eq!(cells(&table.rows[1]), ["10.0.0.2", "", "b"]);
}

#[test]
fn reads_commas_and_bare_line_feeds() {
    let table = csv::read(b"Nama,Catatan\nweb-1,\"satu, dua\"\nweb-2,tiga").unwrap();

    assert_eq!(table.header, ["Nama", "Catatan"]);
    assert_eq!(cells(&table.rows[0]), ["web-1", "satu, dua"]);
    assert_eq!(cells(&table.rows[1]), ["web-2", "tiga"]);
    assert_eq!(table.rows[1].number, 3);
}

#[test]
fn writes_what_it_reads_back_and_runs_no_formula() {
    let values = [
        "=HYPERLINK(\"http://evil.example\")",
        "+62 812",
        "-1",
        "@SUM(A1)",
        "\tindent",
        "'=already quoted",
        "'plain apostrophe",
        "a, \"b\"; c\nd",
        " spaced ",
        "",
    ];

    let file = [csv::row(["Kolom"]), csv::row(values)].concat();
    let table = csv::read(file.as_bytes()).unwrap();
    let read: Vec<&str> = table.rows[0].cells.iter().map(|cell| csv::unguarded(cell)).collect();

    assert_eq!(read, values);
    for cell in &table.rows[0].cells {
        assert!(
            !cell.starts_with(['=', '+', '-', '@', '\t']),
            "{cell:?} would run as a formula"
        );
    }
}

#[laravel::test]
async fn says_what_is_wrong_with_a_file(_app: Application) {
    let too_many = format!("Nama\n{}", "x\n".repeat(MAX_ROWS + 1));
    let refusals: [(&[u8], &str); 4] = [
        (
            b"Nama\n\"never closed\n",
            "Tanda kutip yang dibuka di baris 2 tidak pernah ditutup.",
        ),
        (b"\xffNama\n", "Simpan file sebagai CSV UTF-8, lalu unggah lagi."),
        (b"\r\n\r\n", "File-nya kosong."),
        (too_many.as_bytes(), "File ini berisi 1001 baris."),
    ];

    for (file, message) in refusals {
        let error = csv::read(file).unwrap_err();

        assert!(error.starts_with(message), "{error}");
    }

    assert!(csv::read(format!("Nama\n{}", "x\n".repeat(MAX_ROWS)).as_bytes()).is_ok());
}
