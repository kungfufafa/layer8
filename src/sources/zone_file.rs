//! Zone files in the format of BIND, which DNS providers and control panels export.

use laravel::lang;

use crate::sources::clean;
use crate::sources::zone::ZoneRecord;

/// A record of a zone file with the line that it starts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoneLine {
    pub number: usize,
    pub record: ZoneRecord,
    /// Whether the name is outside the zone of the file: the domain given for it, or else its first `$ORIGIN`.
    pub is_outside: bool,
}

#[derive(Debug, Default)]
struct Entry {
    number: usize,
    /// Whether the line starts with a name, rather than a blank that repeats the name before.
    has_owner: bool,
    words: Vec<String>,
    comment: String,
}

/// Reads every record of a zone file. Names without a dot at the end are below `origin`, or below the
/// `$ORIGIN` that the file sets.
pub fn read_zone_file(text: &str, origin: Option<&str>) -> Result<Vec<ZoneLine>, String> {
    let mut origin = origin.map(clean).filter(|origin| !origin.is_empty());
    let mut zone = origin.clone();
    let mut default_ttl = None;
    let mut owner: Option<String> = None;
    let mut lines = Vec::new();
    // Old Macs end a line with a carriage return alone, which would otherwise read as one long line.
    let text = text.replace("\r\n", "\n").replace('\r', "\n");

    for entry in entries(text.strip_prefix('\u{feff}').unwrap_or(&text))? {
        let at = |message: String| on_line(entry.number, &message);
        let mut words = entry.words.iter().map(String::as_str);

        if entry.has_owner {
            let first = words.next().unwrap_or_default();

            match first.to_uppercase().as_str() {
                "$ORIGIN" => {
                    let Some(name) = words.next() else {
                        return Err(at(lang::get!("$ORIGIN needs the domain that follows it.")));
                    };
                    origin = Some(name_in(name, origin.as_deref()).map_err(at)?);
                    zone = zone.or_else(|| origin.clone());
                    continue;
                }
                "$TTL" => {
                    default_ttl = words.next().and_then(ttl_of);
                    continue;
                }
                "$INCLUDE" | "$GENERATE" => {
                    return Err(at(lang::get!(
                        ":directive isn't supported. Export the zone with every record written out.",
                        directive = first.to_uppercase()
                    )));
                }
                directive if directive.starts_with('$') => {
                    return Err(at(lang::get!(
                        ":directive isn't a zone file directive.",
                        directive = first
                    )));
                }
                _ => owner = Some(name_in(first, origin.as_deref()).map_err(at)?),
            }
        }

        let Some(name) = owner.clone() else {
            return Err(at(lang::get!("This record has no name.")));
        };
        let (ttl, record_type, data) = typed(&entry).ok_or_else(|| at(lang::get!("This line isn't a record.")))?;
        let content = content_of(&record_type, &data, origin.as_deref()).map_err(at)?;
        let record = ZoneRecord::new(&name, &record_type, &content);
        // A text can begin with a quote of its own, which `ZoneRecord::new` would take for the quotes around it...
        let record = ZoneRecord {
            content: if record_type == "TXT" { content } else { record.content },
            proxied: proxied_in(&entry.comment),
            ..record
        };

        let is_outside = zone.as_deref().map(str::to_lowercase).is_some_and(|zone| {
            let name = record.name.to_lowercase();
            name != zone && !name.ends_with(&format!(".{zone}"))
        });
        lines.push(ZoneLine {
            number: entry.number,
            record: record.with_ttl(ttl.or(default_ttl)),
            is_outside,
        });
    }

    Ok(lines)
}

fn on_line(number: usize, message: &str) -> String {
    lang::get!("Line :line: :message", line = number.to_string(), message = message)
}

/// The time to live, the type, and the data of a record, after its name. A class such as `IN` may come
/// before or after the time to live.
fn typed(entry: &Entry) -> Option<(Option<u32>, String, Vec<&str>)> {
    let mut words = entry
        .words
        .iter()
        .map(String::as_str)
        .skip(usize::from(entry.has_owner))
        .peekable();
    let mut ttl = None;

    for _ in 0..2 {
        let word = *words.peek()?;

        if let Some(seconds) = ttl_of(word) {
            ttl = Some(seconds);
        } else if !matches!(word.to_uppercase().as_str(), "IN" | "CH" | "HS" | "CS") {
            break;
        }
        words.next();
    }

    let record_type = words.next()?.to_uppercase();

    record_type
        .chars()
        .all(|character| character.is_ascii_alphanumeric())
        .then(|| (ttl, record_type, words.collect()))
}

fn content_of(record_type: &str, data: &[&str], origin: Option<&str>) -> Result<String, String> {
    let name = |word: &str| name_in(word, origin);

    Ok(match (record_type, data) {
        ("TXT", _) => data.concat(),
        ("CNAME" | "NS" | "ALIAS" | "PTR", [target]) => name(target)?,
        ("MX", [priority, host]) => format!("{priority} {}", name(host)?),
        ("SRV", [priority, weight, port, host]) => format!("{priority} {weight} {port} {}", name(host)?),
        _ => data.join(" "),
    })
}

/// A name as written in a zone: `@` for the origin, absolute with a dot at the end, or below the origin.
fn name_in(name: &str, origin: Option<&str>) -> Result<String, String> {
    if let Some(absolute) = name.strip_suffix('.') {
        return Ok(absolute.to_owned());
    }

    let Some(origin) = origin else {
        return Err(lang::get!(
            "Fill in the domain of this zone, because the file writes names without it."
        ));
    };

    Ok(match name {
        "@" => origin.to_owned(),
        name => format!("{name}.{origin}"),
    })
}

/// Seconds, also written as `1h30m` or `1d`.
fn ttl_of(text: &str) -> Option<u32> {
    if let Ok(seconds) = text.parse() {
        return Some(seconds);
    }

    let mut total: u32 = 0;
    let mut number = String::new();

    for character in text.to_lowercase().chars() {
        if character.is_ascii_digit() {
            number.push(character);
            continue;
        }
        let unit = match character {
            's' => 1,
            'm' => 60,
            'h' => 3_600,
            'd' => 86_400,
            'w' => 604_800,
            _ => return None,
        };
        total = total.checked_add(number.parse::<u32>().ok()?.checked_mul(unit)?)?;
        number.clear();
    }

    (number.is_empty() && total > 0).then_some(total)
}

/// Cloudflare writes whether a record goes through its proxy in a comment behind it.
fn proxied_in(comment: &str) -> Option<bool> {
    if comment.contains("cf-proxied:true") {
        Some(true)
    } else if comment.contains("cf-proxied:false") {
        Some(false)
    } else {
        None
    }
}

/// Splits the file into entries: a line, or several that parentheses hold together.
fn entries(text: &str) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    let mut entry = Entry::default();
    let mut depth = 0;

    for (index, line) in text.lines().enumerate() {
        if depth == 0 {
            entry = Entry {
                number: index + 1,
                has_owner: !line.starts_with([' ', '\t']),
                ..Entry::default()
            };
        }

        depth = words_of(line, &mut entry, depth).map_err(|message| on_line(index + 1, &message))?;

        if depth == 0 && !entry.words.is_empty() {
            entries.push(std::mem::take(&mut entry));
        }
    }

    if depth > 0 {
        return Err(on_line(
            entry.number,
            &lang::get!("A parenthesis that opens here is never closed."),
        ));
    }

    Ok(entries)
}

/// Adds the words of one line to an entry, and tells how many parentheses are still open after it.
fn words_of(line: &str, entry: &mut Entry, mut depth: usize) -> Result<usize, String> {
    let mut characters = line.chars().peekable();
    let mut word: Option<String> = None;
    let mut in_quotes = false;

    while let Some(character) = characters.next() {
        match character {
            '\\' => word.get_or_insert_default().push(escaped(&mut characters)),
            '"' if in_quotes => {
                in_quotes = false;
                entry.words.extend(word.take());
            }
            '"' => {
                entry.words.extend(word.take());
                in_quotes = true;
                word = Some(String::new());
            }
            _ if in_quotes => word.get_or_insert_default().push(character),
            ';' => {
                entry.comment.extend(characters.by_ref());
                break;
            }
            '(' => {
                entry.words.extend(word.take());
                depth += 1;
            }
            ')' => {
                entry.words.extend(word.take());
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| lang::get!("A parenthesis closes here that never opened."))?;
            }
            _ if character.is_whitespace() => entry.words.extend(word.take()),
            _ => word.get_or_insert_default().push(character),
        }
    }

    if in_quotes {
        return Err(lang::get!("A quote that opens here is never closed."));
    }
    entry.words.extend(word);

    Ok(depth)
}

/// The character after a backslash: itself, or the one that three digits give.
fn escaped(characters: &mut std::iter::Peekable<std::str::Chars<'_>>) -> char {
    let mut digits = String::new();

    while digits.len() < 3 && characters.peek().is_some_and(char::is_ascii_digit) {
        digits.extend(characters.next());
    }

    match digits.parse::<u8>() {
        Ok(code) if digits.len() == 3 => char::from(code),
        _ if digits.is_empty() => characters.next().unwrap_or('\\'),
        _ => digits.chars().next().unwrap_or('\\'),
    }
}
