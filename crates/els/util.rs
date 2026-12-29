use std::fmt;
use std::fs::{Metadata, metadata};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use erg_common::consts::CASE_SENSITIVE;
use erg_common::normalize_path;
use erg_common::traits::{DequeStream, Immutable, Locational};

use erg_compiler::erg_parser::token::{Token, TokenStream};

use lsp_types::{Position, Range, Url};

use crate::server::ELSResult;

/// See also: `erg_common::pathutil::NormalizedPathBuf`
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NormalizedUrl(Url);

impl Immutable for NormalizedUrl {}

impl fmt::Display for NormalizedUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for NormalizedUrl {
    type Err = Box<dyn std::error::Error>;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        NormalizedUrl::parse(s)
    }
}

impl std::ops::Deref for NormalizedUrl {
    type Target = Url;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<Url> for NormalizedUrl {
    fn as_ref(&self) -> &Url {
        &self.0
    }
}

impl TryFrom<&Path> for NormalizedUrl {
    type Error = Box<dyn std::error::Error>;
    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        NormalizedUrl::from_file_path(path)
    }
}

impl NormalizedUrl {
    fn normalize(url: &str) -> String {
        // FIXME: Some directories are case-sensitive even in Windows
        if cfg!(windows) && !CASE_SENSITIVE {
            url.replace("c%3A", "C:").to_lowercase()
        } else if !CASE_SENSITIVE {
            url.to_lowercase()
        } else {
            url.to_string()
        }
    }

    pub fn new(url: Url) -> NormalizedUrl {
        Self(Url::parse(&Self::normalize(url.as_str())).unwrap())
    }

    pub fn parse(uri: &str) -> ELSResult<NormalizedUrl> {
        Ok(NormalizedUrl(Url::parse(&Self::normalize(uri))?))
    }

    pub fn from_file_path<P: AsRef<Path>>(path: P) -> ELSResult<Self> {
        Ok(NormalizedUrl::new(Url::from_file_path(&path).map_err(
            |_| format!("Invalid path: {}", path.as_ref().display()),
        )?))
    }

    pub fn raw(self) -> Url {
        self.0
    }
}

// Two column units meet in this crate. The lexer, and so every `Location`,
// counts columns in `char`s; LSP positions count UTF-16 code units. They agree
// until a line holds a character outside the BMP (`𝒳`, emoji), which is one
// `char` but two units. The functions below only re-shape a `Location` into
// the `Position`/`Range` types and keep the `char` columns -- "char positions".
// They are for comparing with tokens and HIR nodes. Anything that comes from
// or goes to the client must be converted with `FileCache::to_erg_pos` /
// `to_lsp_pos` (or `Server::loc_to_range` and friends), which know the text.

/// `loc` as a range in `char` columns. Not an LSP range: see the note above.
pub(crate) fn char_range_of(loc: erg_common::error::Location) -> Option<Range> {
    let start = Position::new(loc.ln_begin()?.saturating_sub(1), loc.col_begin()?);
    let end = Position::new(loc.ln_end()?.saturating_sub(1), loc.col_end()?);
    Some(Range::new(start, end))
}

/// The start of `loc` in `char` columns. Not an LSP position: see the note above.
pub(crate) fn char_pos_of(loc: erg_common::error::Location) -> Option<Position> {
    // Same origin as `char_range_of(loc).start`: Erg columns are 0-based like LSP.
    // HIR lookup uses `pos_in_loc`, which compares `pos.character` with
    // `col_begin..col_end` directly — do not add a column offset here.
    Some(Position::new(
        loc.ln_begin()?.saturating_sub(1),
        loc.col_begin()?,
    ))
}

/// A zero-width `Location` at the char position `pos`.
pub(crate) fn char_pos_to_loc(pos: Position) -> erg_common::error::Location {
    // A zero-width range at the cursor compares with token spans via
    // `Location`'s overlap order (`col_end <= col_begin` ⇒ less).
    erg_common::error::Location::range(pos.line + 1, pos.character, pos.line + 1, pos.character)
}

/// Whether the char position `pos` lies in `loc`. `pos` must count `char`s
/// (`FileCache::to_erg_pos`), as `loc` does.
pub(crate) fn pos_in_loc<L: Locational>(loc: &L, pos: Position) -> bool {
    let ln_begin = loc.ln_begin().unwrap_or(0);
    let ln_end = loc.ln_end().unwrap_or(0);
    let in_lines = (ln_begin..=ln_end).contains(&(pos.line + 1));
    if ln_begin == ln_end {
        in_lines
            && (loc.col_begin().unwrap_or(0)..loc.col_end().unwrap_or(0)).contains(&pos.character)
    } else {
        in_lines
    }
}

pub(crate) fn roughly_pos_in_loc<L: Locational>(loc: &L, pos: Position) -> bool {
    let ln_begin = loc.ln_begin().unwrap_or(0);
    let ln_end = loc.ln_end().unwrap_or(0);
    let in_lines = (ln_begin..=ln_end).contains(&(pos.line + 1));
    if ln_begin == ln_end {
        in_lines
            && (loc.col_begin().unwrap_or(0)..=loc.col_end().unwrap_or(0)).contains(&pos.character)
    } else {
        in_lines
    }
}

/// The byte offset of the LSP `pos` in `src`, always on a `char` boundary.
///
/// `Position::character` counts UTF-16 code units, not `char`s and not bytes,
/// so every step has to advance the column by `len_utf16()` and the index by
/// `len_utf8()`. A position past the end of the document -- or one landing
/// inside a surrogate pair -- clamps to the nearest boundary at or after it;
/// callers splice with `replace_range`, which panics on anything else.
pub(crate) fn pos_to_byte_index(src: &str, pos: Position) -> usize {
    let mut line = 0;
    let mut col = 0;
    for (index, c) in src.char_indices() {
        // A column past the end of the line clamps to its newline, so a
        // stale/short buffer cannot send the scan onto a later line.
        if line == pos.line && (col >= pos.character || c == '\n') {
            return index;
        }
        if c == '\n' {
            line += 1;
            col = 0;
        } else {
            col += c.len_utf16() as u32;
        }
    }
    // EOF: the end of the document is `src.len()`, not the start of its last
    // character -- `+ 1` there sits inside any multi-byte final character.
    src.len()
}

pub(crate) fn get_token_from_stream(
    stream: &TokenStream,
    pos: Position,
) -> ELSResult<Option<Token>> {
    for token in stream.iter() {
        if pos_in_loc(token, pos) {
            return Ok(Some(token.clone()));
        }
    }
    Ok(None)
}

pub(crate) fn get_metadata_from_uri(uri: &Url) -> ELSResult<Metadata> {
    let path = uri
        .to_file_path()
        .map_err(|_| "failed to convert uri to path")?;
    Ok(metadata(path)?)
}

/// The file of `uri`, or `None` if it is not one (`untitled:`).
pub(crate) fn file_path(uri: &NormalizedUrl) -> Option<PathBuf> {
    uri.to_file_path()
        .or_else(|_| denormalize(uri.clone().raw()).to_file_path())
        .ok()
}

/// For a `uri` that is not a file, the path is the URI itself: it names no file and
/// no module.
pub(crate) fn uri_to_path(uri: &NormalizedUrl) -> PathBuf {
    normalize_path(file_path(uri).unwrap_or_else(|| PathBuf::from(uri.as_str())))
}

pub(crate) fn denormalize(uri: Url) -> Url {
    Url::parse(&uri.as_str().replace("c:", "file:///c%3A")).unwrap_or(uri)
}

#[cfg(test)]
mod tests {
    use super::*;
    use erg_common::error::Location;

    #[test]
    fn char_pos_of_uses_col_begin() {
        let loc = Location::range(2, 0, 2, 1);
        assert_eq!(char_pos_of(loc), Some(Position::new(1, 0)));
        let loc = Location::range(1, 5, 1, 8);
        assert_eq!(char_pos_of(loc), Some(Position::new(0, 5)));
    }

    #[test]
    fn char_pos_of_matches_range_start() {
        let loc = Location::range(3, 4, 3, 10);
        let pos = char_pos_of(loc).unwrap();
        let range = char_range_of(loc).unwrap();
        assert_eq!(pos, range.start);
    }

    #[test]
    fn char_pos_to_loc_keeps_the_column() {
        let pos = Position::new(1, 7);
        let loc = char_pos_to_loc(pos);
        assert_eq!(loc.ln_begin(), Some(2));
        assert_eq!(loc.col_begin(), Some(7));
        assert_eq!(char_pos_of(loc), Some(pos));
    }

    /// Every index this returns is spliced with `replace_range`, which panics
    /// unless both ends are `char` boundaries no greater than `len()`.
    fn assert_usable(src: &str, pos: Position) -> usize {
        let index = pos_to_byte_index(src, pos);
        assert!(
            index <= src.len() && src.is_char_boundary(index),
            "{index} is not a usable index into {src:?}"
        );
        index
    }

    #[test]
    fn a_position_is_a_byte_offset_into_the_line() {
        let src = "one = 1\ntwo = 2\n";
        assert_eq!(assert_usable(src, Position::new(0, 0)), 0);
        assert_eq!(assert_usable(src, Position::new(0, 6)), 6);
        assert_eq!(assert_usable(src, Position::new(1, 0)), 8);
        assert_eq!(assert_usable(src, Position::new(2, 0)), 16);
        assert_eq!(assert_usable("", Position::new(0, 0)), 0);
    }

    #[test]
    fn columns_are_utf16_units_not_bytes() {
        // `お` is 3 bytes but one UTF-16 unit, so column 1 is byte 3.
        let src = "おは = 1\n";
        assert_eq!(assert_usable(src, Position::new(0, 1)), 3);
        assert_eq!(assert_usable(src, Position::new(0, 2)), 6);
        assert_eq!(assert_usable(src, Position::new(0, 3)), 7);
        // `𝒳` is 4 bytes and two UTF-16 units; a column inside the surrogate
        // pair rounds up rather than splitting the character.
        let src = "\u{1D4B3}x";
        assert_eq!(assert_usable(src, Position::new(0, 1)), 4);
        assert_eq!(assert_usable(src, Position::new(0, 2)), 4);
        assert_eq!(assert_usable(src, Position::new(0, 3)), 5);
    }

    /// The IME crash: the last character of the buffer is multi-byte, so the
    /// EOF fallback used to answer with the byte *after its first byte*.
    #[test]
    fn the_end_of_the_document_is_its_length() {
        for src in ["one = 1\nお", "お", "one = 1\n", "x"] {
            let index = assert_usable(src, Position::new(9, 9));
            assert_eq!(index, src.len(), "{src:?}");
        }
        // and the next keystroke there splices cleanly
        let mut code = String::from("one = 1\nお");
        let at = pos_to_byte_index(&code, Position::new(1, 1));
        code.replace_range(at..at, "あ");
        assert_eq!(code, "one = 1\nおあ");
    }

    #[test]
    fn a_column_past_the_end_of_a_line_clamps_to_its_newline() {
        let src = "ab\ncd\n";
        assert_eq!(assert_usable(src, Position::new(0, 99)), 2);
        assert_eq!(assert_usable(src, Position::new(1, 99)), 5);
        // a stale-but-shorter buffer must not walk onto a later line
        let src = "お\nxyz\n";
        assert_eq!(assert_usable(src, Position::new(0, 40)), 3);
    }
}
