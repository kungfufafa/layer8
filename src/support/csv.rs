//! Spreadsheets as text: read the way Excel and Google Sheets write them, and written so that opening
//! one runs nothing.

use laravel::lang;

/// What tells Excel that a file is UTF-8.
pub const BOM: &str = "\u{feff}";

/// The most rows that one file may hold. Every row is checked and saved through its form, which reads the
/// whole inventory, so this many take a few minutes over a big one.
pub const MAX_ROWS: usize = 1_000;

/// The most columns that one file may hold, which is more than any form has fields.
pub const MAX_COLUMNS: usize = 200;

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
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let save_as_utf8 = || lang::get!("Save the file as CSV UTF-8, then upload it again.");
    // UTF-16 without a byte order mark reads as UTF-8 with a NUL beside every letter, so it asks for UTF-8.
    if bytes.iter().take(2).any(|byte| *byte == 0) {
        return Err(save_as_utf8());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| save_as_utf8())?;
    refuse_nul(text)?;
    let separator = separator_of(text);
    let mut lines = records(text, separator)?
        .into_iter()
        .filter(|line| line.cells.iter().any(|cell| !cell.trim().is_empty()));
    let Some(header) = lines.next() else {
        return Err(lang::get!("The file is empty."));
    };
    let rows: Vec<Line> = lines.collect();

    if header.cells.len() > MAX_COLUMNS {
        return Err(lang::get!(
            "The file has :count columns. Keep at most :max, one for each field of the form.",
            count = thousands(header.cells.len()),
            max = thousands(MAX_COLUMNS)
        ));
    }
    if rows.len() > MAX_ROWS {
        return Err(lang::get!(
            "The file has :count rows. Split it into files of at most :max rows.",
            count = thousands(rows.len()),
            max = thousands(MAX_ROWS)
        ));
    }
    let wide = rows.iter().find(|row| {
        row.cells
            .iter()
            .skip(header.cells.len())
            .any(|cell| !cell.trim().is_empty())
    });
    if let Some(row) = wide {
        return Err(lang::get!(
            "Line :line has more cells than the file has columns. Put quotes around a cell that holds a comma or a semicolon.",
            line = row.number.to_string()
        ));
    }

    Ok(Table {
        header: header.cells.into_iter().map(|cell| cell.trim().to_owned()).collect(),
        rows,
    })
}

/// Refuses a NUL character, which no database keeps in a text, with the line that holds it.
pub fn refuse_nul(text: &str) -> Result<(), String> {
    let Some(at) = text.find('\0') else {
        return Ok(());
    };
    let before = &text[..at];
    let line = before.matches('\n').count() + before.matches('\r').count() - before.matches("\r\n").count() + 1;

    Err(lang::get!(
        "Line :line holds a NUL character, which can't be saved. Take it out, then upload the file again.",
        line = line.to_string()
    ))
}

/// A number as the pages write it, with dots between thousands.
pub fn thousands(number: usize) -> String {
    let digits = number.to_string();
    let mut grouped = String::new();

    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(digit);
    }

    grouped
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
    // Kept as the cell grows, since trimming it at every character takes time with the square of its size.
    let mut is_blank = true;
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
            '"' if is_blank => {
                cell.clear();
                is_blank = false;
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
                is_blank = true;
                lines.push(Line {
                    number: starts_on,
                    cells: std::mem::take(&mut cells),
                });
                line_number += 1;
                starts_on = line_number;
            }
            _ if character == separator && !in_quotes => {
                cells.push(std::mem::take(&mut cell));
                is_blank = true;
            }
            _ => {
                is_blank &= character.is_whitespace();
                cell.push(character);
            }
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
