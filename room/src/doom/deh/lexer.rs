//! The DeHacked text reader: line splitting with line/column tracking, the
//! `[STRINGS]` backslash-escape mode, and the `[TEXT]` counted character
//! runs. This is the byte-level layer under `super::parser`; it knows
//! nothing about sections or fields.
//!
//! ## Reference fidelity (woof `deh_io.c` / `deh_main.c`)
//!
//! - Line splitting happens on `\n` only; CRLF normalizes to a single LF
//!   and a *lone* CR is an ordinary character inside the line
//!   (`deh_io.c:163-211`: `DEH_GetChar` folds CRLF to LF, `DEH_ReadLine`
//!   terminates only on `\n`). The line number of a `DehLine` is the
//!   1-based source line its first character sat on.
//! - NUL bytes are dropped from lines (`deh_io.c:326-331`); they still
//!   count inside `[TEXT]` runs, which read raw characters.
//! - `extended = true` (only used inside `[STRINGS]`,
//!   `deh_main.c:284-286`) turns on the backslash escapes
//!   (`deh_io.c:287-318`): `\n` embeds a linefeed, and a backslash
//!   immediately before the line end continues the line -- the blanks
//!   before the backslash are kept, the indentation of the continuation is
//!   dropped (documented in `boom docs/boomdeh.txt:355-360`).
//! - Non-UTF-8 input cannot panic: line and run text is converted with
//!   `String::from_utf8_lossy` (real patches are ASCII; foreign bytes
//!   become U+FFFD in the IR, never a trap). The cheat-value 0xff
//!   padding truncates on exactly that replacement char -- the byte
//!   itself is not byte-preserving here (`parser::cheat_line`).

/// One physical line of the patch, post-normalization.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DehLine
{
    /// 1-based source line number.
    pub number: u32,
    /// 1-based column of the line's first non-whitespace byte; blank lines
    /// carry 1. Mirrors the reference's leading-whitespace strip
    /// (`deh_main.c:298-301`) while keeping the original offset for
    /// diagnostics.
    pub column: u32,
    /// The line content without its terminator (NULs dropped).
    pub text: String
}

impl DehLine
{
    /// True when the line is empty or all whitespace (`IsWhitespace`,
    /// `deh_main.c:172-183`): such a line ends the current section.
    pub fn is_blank(&self) -> bool { self.text.bytes().all(is_c_space) }

    /// The line's leading token, i.e. the first whitespace-delimited word
    /// (`sscanf(line, "%19s", ...)`, `deh_main.c:344`), or `None` when the
    /// line carries no token.
    pub fn leading_token(&self) -> Option<&str>
    {
        self.text.split(c_space_char).find(|t| !t.is_empty())
    }
}

/// C `isspace` over bytes: the character class the reference lexer trims
/// and blanks with.
pub(super) fn is_c_space(b: u8) -> bool { c_is_space(b) }

fn c_is_space(b: u8) -> bool { matches!(b, b' ' | b'\t' | b'\x0b' | b'\x0c' | b'\r' | b'\n') }

/// The same class over `char`, for `str`-side splits and trims.
fn c_space_char(c: char) -> bool
{
    matches!(c, ' ' | '\t' | '\x0b' | '\x0c' | '\r' | '\n')
}

/// The byte-level reader over one `.deh`/`.bex` payload.
pub struct Lexer<'a>
{
    src: &'a [u8],
    pos: usize,
    /// Line number of the next character to be read (1-based).
    line: u32
}

impl<'a> Lexer<'a>
{
    pub fn new(src: &'a [u8]) -> Lexer<'a> { Lexer { src, pos: 0, line: 1 } }

    /// The current 1-based line number (the line the reader sits on).
    pub fn line(&self) -> u32 { self.line }

    /// The next normalized character, `None` at end of input. CRLF and LF
    /// both yield `b'\n'` (and advance the line counter); a lone CR yields
    /// `b'\r'` and leaves the following byte unread
    /// (`deh_io.c:163-211`).
    fn get_char(&mut self) -> Option<u8>
    {
        if self.pos >= self.src.len()
        {
            return None;
        }

        let c = self.src[self.pos];

        if c == b'\r'
        {
            self.pos += 1;
            if self.pos < self.src.len() && self.src[self.pos] == b'\n'
            {
                self.pos += 1;
                self.line += 1;
                return Some(b'\n');
            }

            return Some(b'\r');
        }

        self.pos += 1;
        if c == b'\n'
        {
            self.line += 1;
        }

        Some(c)
    }

    /// Reads one line: characters up to (and dropping) the terminating LF.
    /// `None` only when the input is exhausted before any line content
    /// (`c < 0 && pos == 0`, `deh_io.c:274-279`); a trailing fragment
    /// without LF still comes back as a line.
    ///
    /// With `extended`, the `[STRINGS]` backslash escapes are active
    /// (`deh_io.c:264-335`): `\n` pushes a linefeed, `\` at end of line
    /// continues onto the next line -- blanks before the backslash are
    /// kept, the continuation's leading blanks are dropped, and the first
    /// LF after a continuation terminates the line.
    pub fn next_line(&mut self, extended: bool) -> Option<DehLine>
    {
        let number = self.line;
        let mut bytes: Vec<u8> = Vec::new();
        let mut escaped = false;

        loop
        {
            let mut c = match self.get_char()
            {
                Some(c) => c,
                // End of input: a line with content terminates normally, an
                // empty line means there is no line left.
                None =>
                {
                    if bytes.is_empty()
                    {
                        return None;
                    }
                    break;
                }
            };

            if extended && c == b'\\'
            {
                match self.get_char()
                {
                    // "\n" inside the string is an internal linefeed
                    // (deh_io.c:292-298).
                    Some(b'n') =>
                    {
                        bytes.push(b'\n');
                        continue;
                    }
                    // A backslash right before the line end continues the
                    // line (deh_io.c:300-306).
                    Some(b'\n') =>
                    {
                        escaped = true;
                        continue;
                    }
                    // Any other byte after a backslash is processed
                    // normally -- the backslash itself is dropped
                    // (deh_io.c:288-307 falls through with the new `c`).
                    Some(other) => { c = other }
                    // Backslash at EOF: the C code falls through to the
                    // end-of-line branch with `c < 0` -- the line ends.
                    None => break
                }
            }

            // After a continuation, blanks before the first content byte
            // are not part of the string; the first LF after the
            // continuation still ends it (deh_io.c:309-318).
            if escaped && c_is_space(c) && c != b'\n'
            {
                continue;
            }

            escaped = false;

            if c == b'\n'
            {
                break;
            }

            if c != 0
            {
                bytes.push(c);
            }
        }

        Some(Self::finish_line(number, bytes))
    }

    /// Reads exactly `n` normalized characters -- the `[TEXT]` counted run
    /// (`deh_text.c:152-163`: raw `DEH_GetChar` per count; CRLF is one
    /// character, NULs count). Returns the lossy text plus the count
    /// actually read; a short read means the file ended inside the run and
    /// the caller emits the truncation warning (the references apply the
    /// padded/short replacement silently).
    pub fn read_chars(&mut self, n: u32) -> (String, u32)
    {
        let mut bytes = Vec::with_capacity(n as usize);
        let mut read = 0u32;

        while read < n
        {
            match self.get_char()
            {
                Some(c) =>
                {
                    bytes.push(c);
                    read += 1;
                }
                None => break
            }
        }

        (String::from_utf8_lossy(&bytes).into_owned(), read)
    }

    /// Post-processes the raw line bytes: drops NULs (`deh_io.c:326-331`)
    /// and resolves the content column over the C-space class.
    fn finish_line(number: u32, bytes: Vec<u8>) -> DehLine
    {
        let column = bytes.iter().position(|b| !c_is_space(*b)).map_or(1, |i| i + 1) as u32;
        let filtered: Vec<u8> = bytes.into_iter().filter(|b| *b != 0).collect();
        let text = String::from_utf8_lossy(&filtered).into_owned();
        DehLine { number, column, text }
    }
}

#[cfg(test)]
mod tests
{
    use super::{DehLine, Lexer};

    fn lines(src: &str) -> Vec<DehLine>
    {
        let mut lx = Lexer::new(src.as_bytes());
        let mut out = Vec::new();
        while let Some(line) = lx.next_line(false)
        {
            out.push(line);
        }
        out
    }

    #[test]
    fn splits_on_lf_only()
    {
        let ls = lines("a\nbb\n\nccc");
        assert_eq!(ls.len(), 4);
        assert_eq!(ls[0].text, "a");
        assert_eq!(ls[1].text, "bb");
        assert!(ls[2].is_blank());
        assert_eq!(ls[3].text, "ccc");
    }

    #[test]
    fn normalizes_crlf_and_tracks_line_numbers()
    {
        let ls = lines("one\r\ntwo\rthree\nfour");
        assert_eq!(ls.len(), 3);
        assert_eq!(ls[0].text, "one");
        assert_eq!(ls[1].number, 2);
        // A lone CR is content inside the line (splitting is on LF only).
        assert_eq!(ls[1].text, "two\rthree");
        assert_eq!(ls[2].number, 3);
        assert_eq!(ls[2].text, "four");
    }

    #[test]
    fn column_marks_first_content_byte()
    {
        let ls = lines("    Duration = 5\n#comment\n");
        assert_eq!(ls[0].column, 5);
        assert_eq!(ls[1].column, 1);
    }

    #[test]
    fn drops_nul_bytes_from_lines()
    {
        let mut lx = Lexer::new(b"a\x00b\nc".as_slice());
        let a = lx.next_line(false).unwrap();
        let b = lx.next_line(false).unwrap();
        assert_eq!(a.text, "ab");
        assert_eq!(b.text, "c");
    }

    #[test]
    fn leading_token_is_first_word()
    {
        let mut lx = Lexer::new(b"Thing 1 (Zombie Man)\n".as_slice());
        let line = lx.next_line(false).unwrap();
        assert_eq!(line.leading_token(), Some("Thing"));
    }

    #[test]
    fn counted_run_reads_normalized_characters()
    {
        let mut lx = Lexer::new(b"Zombie\r\nShambler\nrest".as_slice());
        let (from, got_from) = lx.read_chars(7);
        let (to, got_to) = lx.read_chars(8);
        assert_eq!((from.as_str(), got_from), ("Zombie\n", 7));
        assert_eq!((to.as_str(), got_to), ("Shambler", 8));
        // The run left the reader right after "Shambler": the next line is
        // the remainder of that physical line (empty), then the tail.
        assert_eq!(lx.line(), 2);
        let blank = lx.next_line(false).unwrap();
        assert!(blank.is_blank());
        let rest = lx.next_line(false).unwrap();
        assert_eq!(rest.text, "rest");
    }

    #[test]
    fn counted_run_reports_short_read_at_eof()
    {
        let mut lx = Lexer::new(b"short".as_slice());
        let (text, got) = lx.read_chars(10);
        assert_eq!((text.as_str(), got), ("short", 5));
    }

    #[test]
    fn extended_newline_escape_embeds_a_linefeed()
    {
        let mut lx = Lexer::new(b"QUIT = quit?\\n\\nrealy/n\n".as_slice());
        let line = lx.next_line(true).unwrap();
        assert_eq!(line.text, "QUIT = quit?\n\nrealy/n");
    }

    #[test]
    fn extended_backslash_continues_the_line()
    {
        // The blank before the backslash stays; the continuation's
        // indentation is dropped (boomdeh.txt:355-360).
        let mut lx = Lexer::new(b"LONG = one \\\n    two\n".as_slice());
        let line = lx.next_line(true).unwrap();
        assert_eq!(line.text, "LONG = one two");
    }

    #[test]
    fn extended_mode_is_off_by_default()
    {
        let mut lx = Lexer::new(b"LONG = one \\\n    two\n".as_slice());
        let line = lx.next_line(false).unwrap();
        assert_eq!(line.text, "LONG = one \\");
    }

    #[test]
    fn extended_continuation_ends_at_first_lf()
    {
        // Content after the continuation ends the line at the next LF
        // (deh_io.c:309-324); a second `\`-LF merely keeps continuing.
        let mut lx = Lexer::new(b"A = x\\\n\\\nnext\nmore\n".as_slice());
        let line = lx.next_line(true).unwrap();
        assert_eq!(line.text, "A = xnext");
        let line = lx.next_line(true).unwrap();
        assert_eq!(line.text, "more");
    }

    #[test]
    fn eof_mid_line_still_returns_the_fragment()
    {
        let mut lx = Lexer::new(b"tail".as_slice());
        let line = lx.next_line(false);
        assert!(line.is_some());
        assert!(lx.next_line(false).is_none());
    }
}
