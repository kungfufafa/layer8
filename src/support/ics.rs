//! Writes iCalendar as RFC 5545 asks for it: text values escaped, every line ended with CRLF, and lines longer than
//! 75 octets folded onto the next with a space, never inside a character.

/// The longest line, in octets, without its CRLF.
const LINE_OCTETS: usize = 75;

/// A calendar that is written one property at a time.
#[derive(Default)]
pub struct Calendar {
    text: String,
}

impl Calendar {
    /// A property whose value needs no escaping, such as a date or a link.
    pub fn raw(&mut self, name: &str, value: &str) -> &mut Self {
        self.line(&format!("{name}:{value}"))
    }

    /// A property whose value is text.
    pub fn text(&mut self, name: &str, value: &str) -> &mut Self {
        self.line(&format!("{name}:{}", escape(value)))
    }

    pub fn finish(self) -> String {
        self.text
    }

    fn line(&mut self, line: &str) -> &mut Self {
        let mut octets = 0;
        let mut characters = line.chars().peekable();
        while let Some(character) = characters.next() {
            let size = character.len_utf8();
            let next = characters.peek().map_or(0, |next| next.len_utf8());
            // Some readers trim each folded line, so a space or a tab never ends one...
            let would_end_with_space =
                matches!(character, ' ' | '\t') && next > 0 && octets + size + next > LINE_OCTETS;
            if octets + size > LINE_OCTETS || would_end_with_space {
                self.text.push_str("\r\n ");
                octets = 1;
            }
            self.text.push(character);
            octets += size;
        }
        self.text.push_str("\r\n");

        self
    }
}

/// A text value with its backslashes, semicolons, commas, and line breaks escaped, and without the other control
/// characters, which text may not hold.
pub fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            ';' => escaped.push_str("\\;"),
            ',' => escaped.push_str("\\,"),
            '\n' => escaped.push_str("\\n"),
            '\t' => escaped.push('\t'),
            character if character.is_control() => {}
            character => escaped.push(character),
        }
    }

    escaped
}
