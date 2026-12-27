//! Spreadsheets as text: read the way Excel and Google Sheets write them, and written so that opening
//! one runs nothing.

use laravel::lang;

/// What tells Excel that a file is UTF-8.
pub const BOM: &str = "\u{feff}";

/// The most rows that one file may hold. Every new row goes through its form, which reads the whole
/// inventory, so a preview of this many takes seconds, and of five times as many takes minutes.
pub const MAX_ROWS: usize = 1_000;

/// What cells are written apart with. Excel opens it where a comma is the decimal sign, as in Indonesia.
pub const SEPARATOR: &str = ";";

/// The characters that make a spreadsheet read a cell as a formula.
const FORMULA_STARTS: [char; 5] = ['=', '+', '-', '@', '\t'];

/// A file as read: the header, and every other row with the line that it starts on.
#[derive(Debug, PartialEq, Eq)]
pub struct Table {
    pub header: Vec<String>,
    pub rows: Vec<Line>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub number: usize,
    pub cells: Vec<String>,
}

/// Reads a file in UTF-8, with or without a byte order mark, whose cells are separated by commas or by
/// semicolons, as Excel writes them where a comma is the decimal sign.
pub fn read(bytes: &[u8]) -> Result<Table, String> {
    let text = std::str::from_utf8(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes))
        .map_err(|_| lang::get!("Save the file as CSV UTF-8, then upload it again."))?;
    let separator = separator_of(text);
    let mut lines = records(text, separator)?
        .into_iter()
        .filter(|line| line.cells.iter().any(|cell| !cell.trim().is_empty()));
    let Some(header) = lines.next() else {
        return Err(lang::get!("The file is empty."));
    };
    let rows: Vec<Line> = lines.collect();

    if rows.len() > MAX_ROWS {
        return Err(lang::get!(
            "The file has :count rows. Split it into files of at most :max rows.",
            count = rows.len().to_string(),
            max = MAX_ROWS.to_string()
        ));
    }

    Ok(Table {
        header: header.cells.into_iter().map(|cell| cell.trim().to_owned()).collect(),
        rows,
    })
}

/// Writes one row, with a line end. A file begins with `BOM`, so that Excel reads it as UTF-8.
pub fn row<S: AsRef<str>>(cells: impl IntoIterator<Item = S>) -> String {
    let cells: Vec<String> = cells.into_iter().map(|cell| quoted(&guarded(cell.as_ref()))).collect();

    format!("{}\r\n", cells.join(SEPARATOR))
}

/// A value that a spreadsheet would run as a formula gets an apostrophe in front, which spreadsheets hide.
pub fn guarded(value: &str) -> String {
    if is_formula(value) {
        format!("'{value}")
    } else {
        value.to_owned()
    }
}

/// Takes away the apostrophe that `guarded` put in front, and only that one.
pub fn unguarded(value: &str) -> &str {
    match value.strip_prefix('\'') {
        Some(rest) if is_formula(value) => rest,
        _ => value,
    }
}

/// An apostrophe in front counts too, so that taking one away gives back exactly what was written.
fn is_formula(value: &str) -> bool {
    value.trim_start_matches('\'').starts_with(FORMULA_STARTS)
}

fn quoted(value: &str) -> String {
    let needs_quotes = value.contains([',', ';', '"', '\r', '\n']) || value.trim() != value;

    if needs_quotes {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

/// The separator that the header uses most, outside quotes, and the one written here when it uses neither.
fn separator_of(text: &str) -> char {
    let mut in_quotes = false;
    let (mut commas, mut semicolons) = (0, 0);

    for character in text.chars() {
        match character {
            '"' => in_quotes = !in_quotes,
            '\r' | '\n' if !in_quotes => break,
            ',' if !in_quotes => commas += 1,
            ';' if !in_quotes => semicolons += 1,
            _ => {}
        }
    }

    if commas > semicolons { ',' } else { ';' }
}

fn records(text: &str, separator: char) -> Result<Vec<Line>, String> {
    let mut lines = Vec::new();
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut in_quotes = false;
    let mut line_number = 1;
    let mut starts_on = 1;
    let mut quote_opened_on = 1;
    let mut characters = text.chars().peekable();

    while let Some(character) = characters.next() {
        match character {
            '"' if in_quotes && characters.peek() == Some(&'"') => {
                characters.next();
                cell.push('"');
            }
            '"' if in_quotes => in_quotes = false,
            '"' if cell.trim().is_empty() => {
                cell.clear();
                in_quotes = true;
                quote_opened_on = line_number;
            }
            '\r' | '\n' if in_quotes => {
                if character == '\r' && characters.peek() == Some(&'\n') {
                    characters.next();
                }
                cell.push('\n');
                line_number += 1;
            }
            '\r' | '\n' => {
                if character == '\r' && characters.peek() == Some(&'\n') {
                    characters.next();
                }
                cells.push(std::mem::take(&mut cell));
                lines.push(Line {
                    number: starts_on,
                    cells: std::mem::take(&mut cells),
                });
                line_number += 1;
                starts_on = line_number;
            }
            _ if character == separator && !in_quotes => cells.push(std::mem::take(&mut cell)),
            _ => cell.push(character),
        }
    }

    if in_quotes {
        return Err(lang::get!(
            "A quote that opens on line :line is never closed.",
            line = quote_opened_on.to_string()
        ));
    }

    if !cell.is_empty() || !cells.is_empty() {
        cells.push(cell);
        lines.push(Line {
            number: starts_on,
            cells,
        });
    }

    Ok(lines)
}
