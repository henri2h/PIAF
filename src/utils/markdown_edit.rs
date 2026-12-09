//! Markdown in a plain-text editor (notes): how each line looks while it is
//! typed ([`style_lines`]: markers dimmed, **bold** bold…), and the edits of
//! the formatting bar and keys (inline styles, line formats, tables, lists).
//! Pure: text in, [`Edit`] out.
//!
//! The text stays plain markdown: styling only colours it, so positions are
//! the same for the editor, the CRDT and the others' cursors.
//!
//! Positions in and out are UTF-16 units, like Freya's editor; ranges inside
//! a line ([`Run`], [`Pair`]) are byte offsets in that line.

use std::ops::Range;

// ── How lines look ─────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RunStyle {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    pub code: bool,
    /// Markdown syntax (`**`, `# `, `|`…): shown dimmed.
    pub marker: bool,
}

/// A piece of a line with one style; a line's runs cover it in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub range: Range<usize>,
    pub style: RunStyle,
}

/// What a line is, from its start.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Block {
    #[default]
    Plain,
    /// `#` to `######`.
    Heading(u8),
    Bullet,
    Numbered,
    /// `- [ ]` / `- [x]` (checked).
    Task(bool),
    Quote,
    Table,
    /// A fence (```) or a line inside one.
    Code,
}

/// An inline style, toggled by the formatting bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inline {
    Bold,
    Italic,
    Strike,
    /// `<u>…</u>`: markdown has no syntax of its own for it.
    Underline,
    Code,
}

impl Inline {
    fn markers(self) -> (&'static str, &'static str) {
        match self {
            Inline::Bold => ("**", "**"),
            Inline::Italic => ("*", "*"),
            Inline::Strike => ("~~", "~~"),
            Inline::Underline => ("<u>", "</u>"),
            Inline::Code => ("`", "`"),
        }
    }

    fn index(self) -> usize {
        self as usize
    }

    fn apply(self, style: &mut RunStyle, on: bool) {
        match self {
            Inline::Bold => style.bold = on,
            Inline::Italic => style.italic = on,
            Inline::Strike => style.strike = on,
            Inline::Underline => style.underline = on,
            Inline::Code => style.code = on,
        }
    }
}

/// Opening and closing markers of a style on a line; `close` is `None` while
/// it isn't closed yet (`**` being typed: what follows already shows bold).
#[derive(Clone, Debug, PartialEq)]
pub struct Pair {
    pub kind: Inline,
    pub open: Range<usize>,
    pub close: Option<Range<usize>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineStyle {
    pub block: Block,
    pub runs: Vec<Run>,
    pub pairs: Vec<Pair>,
}

/// Each line's look (lines split on `\n`; a fence's state carries over).
pub fn style_lines<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<LineStyle> {
    let mut in_fence = false;
    lines
        .into_iter()
        .map(|line| {
            let line = line.strip_suffix('\n').unwrap_or(line);
            let fence = line.trim_start().starts_with("```");
            let style = if fence || in_fence {
                let style = RunStyle {
                    code: true,
                    marker: fence,
                    ..RunStyle::default()
                };
                LineStyle {
                    block: Block::Code,
                    runs: vec![Run {
                        range: 0..line.len(),
                        style,
                    }],
                    pairs: Vec::new(),
                }
            } else {
                style_line(line)
            };
            if fence {
                in_fence = !in_fence;
            }
            style
        })
        .collect()
}

/// One line's look, outside code fences.
pub fn style_line(line: &str) -> LineStyle {
    let prefix = Prefix::of(line);
    let mut out = LineStyle {
        block: prefix.block,
        ..LineStyle::default()
    };
    let marker = RunStyle {
        marker: true,
        ..RunStyle::default()
    };
    if prefix.indent > 0 {
        out.runs.push(Run {
            range: 0..prefix.indent,
            style: RunStyle::default(),
        });
    }
    if prefix.len > prefix.indent {
        out.runs.push(Run {
            range: prefix.indent..prefix.len,
            style: marker,
        });
    }
    if prefix.block == Block::Table && is_separator(line) {
        out.runs.push(Run {
            range: prefix.len..line.len(),
            style: marker,
        });
        return out;
    }
    scan_inline(line, prefix.len, prefix.block == Block::Table, &mut out);
    out
}

/// A line's block marker: `# `, `- `, `1. `, `- [ ] `, `> `, or a table's `|`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Prefix {
    block: Block,
    /// Leading spaces (list nesting).
    indent: usize,
    /// Bytes up to the content (indent included).
    len: usize,
}

impl Prefix {
    fn of(line: &str) -> Self {
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        let rest = &line[indent..];
        let b = rest.as_bytes();
        let plain = Prefix {
            block: Block::Plain,
            indent,
            len: indent,
        };
        let at = |n: usize| Prefix {
            len: indent + n,
            ..plain
        };
        if indent == 0 {
            let hashes = rest.bytes().take_while(|&c| c == b'#').count();
            if (1..=6).contains(&hashes) && b.get(hashes) == Some(&b' ') {
                return Prefix {
                    block: Block::Heading(hashes as u8),
                    ..at(hashes + 1)
                };
            }
        }
        if b.first() == Some(&b'|') {
            return Prefix {
                block: Block::Table,
                ..plain
            };
        }
        if b.first() == Some(&b'>') {
            let n = if b.get(1) == Some(&b' ') { 2 } else { 1 };
            return Prefix {
                block: Block::Quote,
                ..at(n)
            };
        }
        if matches!(b.first(), Some(b'-' | b'*' | b'+')) && b.get(1) == Some(&b' ') {
            if b.len() >= 6
                && b[2] == b'['
                && matches!(b[3], b' ' | b'x' | b'X')
                && b[4] == b']'
                && b[5] == b' '
            {
                return Prefix {
                    block: Block::Task(b[3] != b' '),
                    ..at(6)
                };
            }
            return Prefix {
                block: Block::Bullet,
                ..at(2)
            };
        }
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if (1..=9).contains(&digits)
            && matches!(b.get(digits), Some(b'.' | b')'))
            && b.get(digits + 1) == Some(&b' ')
        {
            return Prefix {
                block: Block::Numbered,
                ..at(digits + 2)
            };
        }
        plain
    }
}

fn is_separator(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('|') && t.contains('-') && t.chars().all(|c| "|-: ".contains(c))
}

fn char_len(line: &str, at: usize) -> usize {
    line[at..].chars().next().map_or(1, char::len_utf8)
}

fn is_word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric())
}

/// Inline styles from byte `from`: runs and marker pairs into `out`.
fn scan_inline(line: &str, from: usize, table: bool, out: &mut LineStyle) {
    let b = line.as_bytes();
    let mut style = RunStyle::default();
    // Index in `out.pairs` of each open style.
    let mut open: [Option<usize>; 5] = [None; 5];
    let mut text_start = from;
    let mut i = from;
    let prev_char = |i: usize| line[..i].chars().next_back();

    macro_rules! flush {
        ($end:expr) => {
            if $end > text_start {
                out.runs.push(Run {
                    range: text_start..$end,
                    style,
                });
            }
        };
    }
    // Pushes a marker run; the caller moves `i` and `text_start` past it.
    macro_rules! marker {
        ($range:expr) => {
            out.runs.push(Run {
                range: $range,
                style: RunStyle {
                    marker: true,
                    ..style
                },
            })
        };
    }

    while i < line.len() {
        let rest = &line[i..];
        // `code`: nothing styled inside.
        if b[i] == b'`'
            && let Some(len) = rest[1..].find('`')
        {
            flush!(i);
            let (open_r, close_r) = (i..i + 1, i + 1 + len..i + 2 + len);
            marker!(open_r.clone());
            let mut code = style;
            code.code = true;
            if len > 0 {
                out.runs.push(Run {
                    range: open_r.end..close_r.start,
                    style: code,
                });
            }
            out.pairs.push(Pair {
                kind: Inline::Code,
                open: open_r,
                close: Some(close_r.clone()),
            });
            marker!(close_r.clone());
            (i, text_start) = (close_r.end, close_r.end);
            continue;
        }
        if b[i] == b'\\' && i + 1 < line.len() {
            flush!(i);
            marker!(i..i + 1);
            // The escaped character is text.
            text_start = i + 1;
            i += 1 + char_len(line, i + 1);
            continue;
        }
        if table && b[i] == b'|' {
            flush!(i);
            marker!(i..i + 1);
            (i, text_start) = (i + 1, i + 1);
            continue;
        }
        let tag = |t: &str| {
            rest.get(..t.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(t))
        };
        let (kind, len) = if rest.starts_with("**") {
            (Some(Inline::Bold), 2)
        } else if rest.starts_with("~~") {
            (Some(Inline::Strike), 2)
        } else if tag("<u>") {
            (Some(Inline::Underline), 3)
        } else if tag("</u>") {
            (Some(Inline::Underline), 4)
        } else if b[i] == b'*' || b[i] == b'_' {
            (Some(Inline::Italic), 1)
        } else {
            (None, 0)
        };
        let Some(kind) = kind else {
            i += char_len(line, i);
            continue;
        };
        let after = line[i + len..].chars().next();
        let before = prev_char(i);
        let active = open[kind.index()];
        let closing_tag = kind == Inline::Underline && len == 4;
        let takes = match (kind, active) {
            (Inline::Underline, Some(_)) => closing_tag,
            (Inline::Underline, None) => !closing_tag,
            // Closes after text, not after a space.
            (_, Some(_)) => !before.is_some_and(char::is_whitespace),
            // `**` and `~~` show their style as soon as typed; a single `*`
            // or `_` only with a closer (`2 * 3`, snake_case).
            (Inline::Italic, None) => {
                let snake = b[i] == b'_' && is_word(before);
                !snake
                    && after.is_some_and(|c| !c.is_whitespace())
                    && line[i + 1..].contains(b[i] as char)
            }
            (_, None) => after.is_none_or(|c| !c.is_whitespace()),
        };
        if !takes {
            i += len;
            continue;
        }
        flush!(i);
        match active {
            Some(pair) => {
                marker!(i..i + len);
                out.pairs[pair].close = Some(i..i + len);
                kind.apply(&mut style, false);
                open[kind.index()] = None;
            }
            None => {
                kind.apply(&mut style, true);
                out.pairs.push(Pair {
                    kind,
                    open: i..i + len,
                    close: None,
                });
                open[kind.index()] = Some(out.pairs.len() - 1);
                marker!(i..i + len);
            }
        }
        (i, text_start) = (i + len, i + len);
    }
    flush!(line.len());
}

/// A line without its markdown syntax (markers, a table's pipes): for
/// previews. Code fences aren't known line by line: their text is kept.
pub fn plain(line: &str) -> String {
    let style = style_line(line);
    let table = style.block == Block::Table;
    let mut out = String::new();
    for run in &style.runs {
        let text = &line[run.range.clone()];
        if !run.style.marker {
            out.push_str(text);
        } else if table && text.contains('|') {
            out.push('|');
        }
    }
    // A table's cells, apart: "Bread, 2", not "Bread 2" (a cell may hold spaces).
    if table {
        return out
            .split('|')
            .map(|cell| cell.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|cell| !cell.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
    }
    out
}

// ── Edits ──────────────────────────────────────────────────────────────────

/// One replaced range (UTF-16, in the text before) and the selection after
/// (anchor, head).
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub start: usize,
    pub removed: usize,
    pub inserted: String,
    pub selection: (usize, usize),
}

fn to_byte(text: &str, pos: usize) -> usize {
    let mut units = 0;
    for (i, c) in text.char_indices() {
        if units >= pos {
            return i;
        }
        units += c.len_utf16();
    }
    text.len()
}

fn to_u16(text: &str, byte: usize) -> usize {
    text[..byte].encode_utf16().count()
}

/// Replaces bytes `range` of `text` with `new`; `selection` in bytes of the
/// text after.
fn replace(text: &str, range: Range<usize>, new: &str, selection: (usize, usize)) -> Edit {
    let after = format!("{}{new}{}", &text[..range.start], &text[range.end..]);
    Edit {
        start: to_u16(text, range.start),
        removed: text[range.clone()].encode_utf16().count(),
        inserted: new.to_string(),
        selection: (to_u16(&after, selection.0), to_u16(&after, selection.1)),
    }
}

/// The line holding byte `at`, without its `\n`.
fn line_at(text: &str, at: usize) -> Range<usize> {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    start..end
}

fn sorted((a, b): (usize, usize)) -> (usize, usize) {
    (a.min(b), a.max(b))
}

/// The longest word looked up by the "/" menu.
const SLASH_MAX: usize = 16;

/// A "/" starting the cursor's line (after any indent) and the word typed
/// after it so far: the "/" menu's query, with the slash's position (UTF-16).
/// Not in a code block, nor once something else than a word follows it (a
/// path, a fraction).
pub fn slash_query(text: &str, cursor: usize) -> Option<(usize, String)> {
    let at = to_byte(text, cursor);
    let line = line_at(text, at);
    let typed = text[line.start..at].trim_start_matches([' ', '\t']);
    let query = typed.strip_prefix('/')?;
    if query.chars().count() > SLASH_MAX || !query.chars().all(char::is_alphanumeric) {
        return None;
    }
    let lines: Vec<&str> = text[..line.end].split('\n').collect();
    if style_lines(lines.iter().copied())
        .last()
        .is_some_and(|style| style.block == Block::Code)
    {
        return None;
    }
    Some((to_u16(text, at - query.len() - 1), query.to_string()))
}

/// Replaces the "/word" from `slash` to `cursor` (UTF-16) with `block`, the
/// cursor `caret` bytes into it.
pub fn slash_replace(text: &str, slash: usize, cursor: usize, block: &str, caret: usize) -> Edit {
    let (from, to) = (to_byte(text, slash), to_byte(text, cursor));
    replace(text, from..to, block, (from + caret, from + caret))
}

/// Whether the line before the one holding `at` (UTF-16) has text: a
/// divider under it would make it a heading.
pub fn follows_text(text: &str, at: usize) -> bool {
    let start = line_at(text, to_byte(text, at)).start;
    start > 0 && !text[line_at(text, start - 1)].trim().is_empty()
}

/// What applies where the cursor is: the formatting bar's highlighted buttons.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Active {
    pub inline: Vec<Inline>,
    pub block: Block,
}

impl Active {
    pub fn has(&self, kind: Inline) -> bool {
        self.inline.contains(&kind)
    }
}

pub fn active(text: &str, cursor: usize) -> Active {
    let at = to_byte(text, cursor);
    let line = line_at(text, at);
    let style = style_lines(text[..line.end].split('\n'))
        .pop()
        .unwrap_or_default();
    let col = at - line.start;
    Active {
        inline: style
            .pairs
            .iter()
            .filter(|p| p.open.end <= col && p.close.as_ref().is_none_or(|c| col <= c.start))
            .map(|p| p.kind)
            .collect(),
        block: style.block,
    }
}

/// Bold, italic…: on the selection, or the word under the cursor, or markers
/// to type between. Inside that style already, it comes off.
pub fn toggle_inline(text: &str, selection: (usize, usize), kind: Inline) -> Edit {
    let (a, b) = sorted(selection);
    let (a, b) = (to_byte(text, a), to_byte(text, b));
    let line = line_at(text, a);
    let (open, close) = kind.markers();

    // Already styled around it: unwrap.
    if b <= line.end {
        let style = style_line(&text[line.clone()]);
        let (ca, cb) = (a - line.start, b - line.start);
        let around = style.pairs.iter().find(|p| {
            p.kind == kind && p.open.end <= ca && p.close.as_ref().is_none_or(|c| cb <= c.start)
        });
        if let Some(pair) = around {
            let shift = |r: &Range<usize>| r.start + line.start..r.end + line.start;
            // Typing at its end (`**bold|**`): step out of it, as a word
            // processor's B does, instead of unbolding what was typed.
            if a == b
                && let Some(close) = pair.close.as_ref().map(shift)
                && a == close.start
                && close.start > pair.open.end + line.start
            {
                return replace(text, a..a, "", (close.end, close.end));
            }
            let open_r = shift(&pair.open);
            let sel = (a - open_r.len(), b - open_r.len());
            return match pair.close.as_ref().map(shift) {
                Some(close_r) => replace(
                    text,
                    open_r.start..close_r.end,
                    &text[open_r.end..close_r.start],
                    sel,
                ),
                // Not closed yet: the opening marker goes.
                None => replace(text, open_r, "", sel),
            };
        }
    }

    // Nothing selected: the word under the cursor, else an empty pair.
    if a == b {
        let word = |c: char| c.is_alphanumeric() || c == '\'';
        let start = text[..a]
            .char_indices()
            .rev()
            .take_while(|(_, c)| word(*c))
            .last()
            .map_or(a, |(i, _)| i);
        let end = text[a..]
            .char_indices()
            .find(|(_, c)| !word(*c))
            .map_or(text.len(), |(i, _)| a + i);
        if start < a && a < end {
            let new = format!("{open}{}{close}", &text[start..end]);
            return replace(text, start..end, &new, (a + open.len(), a + open.len()));
        }
        let new = format!("{open}{close}");
        let at = a + open.len();
        return replace(text, a..a, &new, (at, at));
    }

    // Markers hug the text: `**word** `, never `**word **`.
    let selected = &text[a..b];
    let lead = selected.len() - selected.trim_start().len();
    let trail = selected.len() - selected.trim_end().len();
    let (a, b) = (a + lead, (b - trail).max(a + lead));
    let selected = &text[a..b];
    if selected.len() >= open.len() + close.len()
        && selected.starts_with(open)
        && selected.ends_with(close)
    {
        let inner = &selected[open.len()..selected.len() - close.len()];
        return replace(text, a..b, inner, (a, a + inner.len()));
    }
    let new = format!("{open}{selected}{close}");
    replace(
        text,
        a..b,
        &new,
        (a + open.len(), a + open.len() + selected.len()),
    )
}

/// A line format from the formatting bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineFormat {
    /// Cycles: none → `#` → `##` → `###` → none.
    Heading,
    Bullet,
    Numbered,
    /// Cycles: none → `- [ ]` → `- [x]` → none.
    Task,
    Quote,
}

/// Applies `format` to every line of the selection (or takes it off when the
/// first line already has it).
pub fn toggle_line(text: &str, selection: (usize, usize), format: LineFormat) -> Edit {
    let (a, b) = sorted(selection);
    let (a, b) = (to_byte(text, a), to_byte(text, b));
    let start = line_at(text, a).start;
    let end = line_at(text, b).end;
    let lines: Vec<&str> = text[start..end].split('\n').collect();
    let first = Prefix::of(lines[0]).block;

    let mut out = String::new();
    // Per line: where its content starts, before and after.
    let mut map: Vec<(usize, usize)> = Vec::new();
    let mut old_at = start;
    for (n, line) in lines.iter().enumerate() {
        let prefix = Prefix::of(line);
        let indent = &line[..prefix.indent];
        let content = &line[prefix.len..];
        let new_prefix = match (format, first) {
            (LineFormat::Heading, Block::Heading(level)) if level < 3 => {
                format!("{} ", "#".repeat(level as usize + 1))
            }
            (LineFormat::Heading, Block::Heading(_)) => String::new(),
            (LineFormat::Heading, _) => "# ".to_string(),
            (LineFormat::Bullet, Block::Bullet)
            | (LineFormat::Numbered, Block::Numbered)
            | (LineFormat::Task, Block::Task(true))
            | (LineFormat::Quote, Block::Quote) => indent.to_string(),
            (LineFormat::Bullet, _) => format!("{indent}- "),
            (LineFormat::Numbered, _) => format!("{indent}{}. ", n + 1),
            (LineFormat::Task, Block::Task(false)) => format!("{indent}- [x] "),
            (LineFormat::Task, _) => format!("{indent}- [ ] "),
            (LineFormat::Quote, _) => "> ".to_string(),
        };
        // A table row stays one: its `|` isn't a prefix to replace.
        let content = if prefix.block == Block::Table {
            &line[prefix.indent..]
        } else {
            content
        };
        map.push((
            old_at + line.len() - content.len(),
            start + out.len() + new_prefix.len(),
        ));
        out.push_str(&new_prefix);
        out.push_str(content);
        if n + 1 < lines.len() {
            out.push('\n');
        }
        old_at += line.len() + 1;
    }
    // The cursor keeps its place in the text; one in the old marker goes to
    // the content's start.
    let line_starts: Vec<usize> = lines
        .iter()
        .scan(start, |at, line| {
            let line_start = *at;
            *at += line.len() + 1;
            Some(line_start)
        })
        .collect();
    let map_pos = |p: usize| {
        let n = line_starts.iter().rposition(|s| *s <= p).unwrap_or(0);
        let (old_content, new_content) = map[n];
        new_content + p.saturating_sub(old_content)
    };
    let sel = if selection.0 <= selection.1 {
        (map_pos(a), map_pos(b))
    } else {
        (map_pos(b), map_pos(a))
    };
    replace(text, start..end, &out, sel)
}

/// A checklist item's box (`- [ ]`, from the line's start up to its `]`):
/// where a tap checks it. Bytes, which are UTF-16 units too (ASCII).
pub fn task_box(line: &str) -> Option<Range<usize>> {
    let prefix = Prefix::of(line);
    let Block::Task(_) = prefix.block else {
        return None;
    };
    let end = line[..prefix.len].rfind(']')? + 1;
    Some(0..end)
}

/// Checks or unchecks the item on the line starting at `line_start`
/// (UTF-16); the selection is kept (the text keeps its length).
pub fn toggle_task(text: &str, line_start: usize, selection: (usize, usize)) -> Option<Edit> {
    let start = to_byte(text, line_start);
    let line = &text[line_at(text, start)];
    let Block::Task(checked) = Prefix::of(line).block else {
        return None;
    };
    let mark = start + task_box(line)?.end - 2;
    Some(Edit {
        start: to_u16(text, mark),
        removed: 1,
        inserted: if checked { " " } else { "x" }.to_string(),
        selection,
    })
}

// ── Tables ─────────────────────────────────────────────────────────────────

/// Byte ranges of a row's cells (between its pipes, spaces included).
fn cells(line: &str) -> Vec<Range<usize>> {
    let mut pipes: Vec<usize> = Vec::new();
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match c {
            '\\' if !escaped => escaped = true,
            '|' if !escaped => pipes.push(i),
            _ => escaped = false,
        }
        if c != '\\' {
            escaped = false;
        }
    }
    let mut out: Vec<Range<usize>> = pipes.windows(2).map(|w| w[0] + 1..w[1]).collect();
    // No closing pipe: the last cell runs to the end.
    if let Some(&last) = pipes.last()
        && !line[last + 1..].trim().is_empty()
    {
        out.push(last + 1..line.len());
    }
    out
}

fn is_row(line: &str) -> bool {
    line.trim_start().starts_with('|')
}

/// The table's lines (byte ranges in `text`) around the line at `at`.
fn table_lines(text: &str, at: usize) -> Option<Vec<Range<usize>>> {
    let line = line_at(text, at);
    if !is_row(&text[line.clone()]) {
        return None;
    }
    let mut lines = vec![line.clone()];
    let mut start = line.start;
    while start > 0 {
        let prev = line_at(text, start - 1);
        if !is_row(&text[prev.clone()]) {
            break;
        }
        start = prev.start;
        lines.insert(0, prev);
    }
    let mut end = line.end;
    while end < text.len() {
        let next = line_at(text, end + 1);
        if !is_row(&text[next.clone()]) {
            break;
        }
        end = next.end;
        lines.push(next);
    }
    Some(lines)
}

/// A cell's text without its padding; an empty cell: a spot in its middle.
fn cell_content(line: &str, cell: &Range<usize>) -> Range<usize> {
    let raw = &line[cell.clone()];
    let lead = raw.len() - raw.trim_start().len();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        let at = cell.start + (raw.len().min(1));
        return at..at;
    }
    cell.start + lead..cell.start + lead + trimmed.len()
}

fn row_text(cells: &[String]) -> String {
    let mut out = String::from("|");
    for cell in cells {
        out.push(' ');
        out.push_str(cell);
        out.push_str(" |");
    }
    out
}

/// Tab in a table: the next (or previous) cell, selected; past the last cell,
/// a new row. `None` outside tables.
pub fn table_step(text: &str, cursor: usize, back: bool) -> Option<Edit> {
    let at = to_byte(text, cursor);
    let lines = table_lines(text, at)?;
    let mut spots: Vec<Range<usize>> = Vec::new();
    let mut current = 0;
    for line in &lines {
        let row = &text[line.clone()];
        if is_separator(row) {
            continue;
        }
        for cell in cells(row) {
            let abs = cell.start + line.start..cell.end + line.start;
            if abs.start <= at {
                current = spots.len();
            }
            let content = cell_content(row, &cell);
            spots.push(content.start + line.start..content.end + line.start);
        }
    }
    let target = if back {
        current.checked_sub(1)
    } else {
        Some(current + 1)
    };
    match target.and_then(|t| spots.get(t)) {
        Some(spot) => Some(replace(text, at..at, "", (spot.start, spot.end))),
        None if !back => Some(table_add_row(text, to_u16(text, lines.last()?.start))),
        None => None,
    }
}

/// A row under the cursor's (under the header's separator when in the
/// header), the cursor in its first cell.
pub fn table_add_row(text: &str, cursor: usize) -> Edit {
    let at = to_byte(text, cursor);
    let Some(lines) = table_lines(text, at) else {
        return replace(text, at..at, "", (at, at));
    };
    let current = lines
        .iter()
        .position(|l| l.contains(&at) || l.end == at)
        .unwrap_or(0);
    // Not between the header and its separator.
    let after = if lines
        .get(current + 1)
        .is_some_and(|l| is_separator(&text[l.clone()]))
    {
        current + 1
    } else {
        current
    };
    let cols = cells(&text[lines[current].clone()]).len().max(1);
    let row = row_text(&vec![String::new(); cols]);
    let end = lines[after].end;
    let cursor_at = end + 1 + 2;
    replace(text, end..end, &format!("\n{row}"), (cursor_at, cursor_at))
}

/// A table's cells as text: its header row first, every row as wide as the
/// widest (markdown's column alignment isn't kept).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub rows: Vec<Vec<String>>,
}

impl Table {
    /// `cols` columns, a header and `rows` rows, all empty.
    pub fn empty(cols: usize, rows: usize) -> Self {
        Self {
            rows: vec![vec![String::new(); cols]; rows + 1],
        }
    }

    /// From a table's lines (its separator skipped, `\|` unescaped).
    pub fn parse<'a>(lines: impl IntoIterator<Item = &'a str>) -> Self {
        let mut rows: Vec<Vec<String>> = lines
            .into_iter()
            .filter(|line| !is_separator(line))
            .map(|line| {
                cells(line)
                    .into_iter()
                    .map(|cell| line[cell].trim().replace("\\|", "|"))
                    .collect()
            })
            .collect();
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
        for row in &mut rows {
            row.resize(cols, String::new());
        }
        Self { rows }
    }

    pub fn columns(&self) -> usize {
        self.rows.first().map_or(0, Vec::len)
    }

    /// Nothing written in any cell.
    pub fn is_blank(&self) -> bool {
        self.rows
            .iter()
            .flatten()
            .all(|cell| cell.trim().is_empty())
    }

    /// As markdown: header, separator, rows (a cell's pipes escaped, its
    /// line breaks made spaces: a row is one line).
    pub fn markdown(&self) -> String {
        let cell = |text: &String| text.trim().replace('\n', " ").replace('|', "\\|");
        let mut lines: Vec<String> = Vec::with_capacity(self.rows.len() + 1);
        for (n, row) in self.rows.iter().enumerate() {
            lines.push(row_text(&row.iter().map(cell).collect::<Vec<_>>()));
            if n == 0 {
                lines.push(row_text(&vec!["---".to_string(); row.len()]));
            }
        }
        lines.join("\n")
    }
}

/// The table at the cursor (UTF-16), if it is in one.
pub fn table_at(text: &str, cursor: usize) -> Option<Table> {
    let lines = table_lines(text, to_byte(text, cursor))?;
    Some(Table::parse(lines.iter().map(|l| &text[l.clone()])))
}

/// The lines (indices) of each table, from `style_lines` and the lines:
/// pipes with a separator (`| --- |`) under the first row, as markdown has
/// it (a lone `|` line is text).
pub fn table_blocks(styles: &[LineStyle], lines: &[&str]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (i, style) in styles.iter().enumerate() {
        if style.block != Block::Table {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.end == i => last.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out.retain(|block| {
        block.len() >= 2 && lines.get(block.start + 1).is_some_and(|l| is_separator(l))
    });
    out
}

/// Writes `table` over the one at the cursor (UTF-16), else as a new one
/// there, with the blank lines markdown needs around it. A blank table is
/// removed (a new one isn't added). The cursor goes under the table, on a
/// line of its own, so the text goes on after it.
pub fn write_table(text: &str, cursor: usize, table: &Table) -> Edit {
    let at = to_byte(text, cursor);
    let markdown = table.markdown();
    if let Some(lines) = table_lines(text, at) {
        let start = lines[0].start;
        let end = lines.last().map_or(start, |l| l.end);
        if table.is_blank() {
            // The table and its line break; between blank lines, one of
            // them too (they were there for the table).
            let end = if text[end..].starts_with('\n') {
                end + 1
            } else {
                end
            };
            let blank_above = start == 0 || text[..start - 1].ends_with('\n') || start == 1;
            let end = if blank_above && text[end..].starts_with('\n') {
                end + 1
            } else {
                end
            };
            return replace(text, start..end, "", (start, start));
        }
        let after = below(text, end);
        let cursor_at = start + markdown.len() + 1;
        return replace(
            text,
            start..end,
            &format!("{markdown}{after}"),
            (cursor_at, cursor_at),
        );
    }
    if table.is_blank() {
        return replace(text, at..at, "", (at, at));
    }
    let line = line_at(text, at);
    let empty_line = text[line.clone()].trim().is_empty();
    // On this line if it is empty, else after it.
    let range = if empty_line {
        line.clone()
    } else {
        line.end..line.end
    };
    let mut before = String::new();
    if !empty_line {
        before.push('\n');
    }
    // A blank line above, unless there is one or this is the top.
    let text_above = if empty_line {
        line.start > 0 && !text[line_at(text, line.start - 1)].trim().is_empty()
    } else {
        true
    };
    if text_above {
        before.push('\n');
    }
    let after = below(text, range.end);
    let cursor_at = range.start + before.len() + markdown.len() + 1;
    replace(
        text,
        range,
        &format!("{before}{markdown}{after}"),
        (cursor_at, cursor_at),
    )
}

/// What goes after a table ending at `end` so that a blank line follows it
/// (text right under a table would be a row).
fn below(text: &str, end: usize) -> &'static str {
    match text[end..].strip_prefix('\n') {
        // The end of the text: a line to go on with.
        None => "\n",
        Some(rest) if rest.split('\n').next().unwrap_or("").trim().is_empty() => "",
        Some(_) => "\n",
    }
}

// ── Typing ─────────────────────────────────────────────────────────────────

/// After a newline typed at `newline` (UTF-16, in `text`, which has it):
/// a list item goes on (`- `, `2. `, `- [ ] `, `> `), an empty one ends the
/// list; in a table, a new row (an empty last row ends the table).
pub fn continue_block(text: &str, newline: usize) -> Option<Edit> {
    let n = to_byte(text, newline);
    if text.as_bytes().get(n) != Some(&b'\n') {
        return None;
    }
    let prev = line_at(text, n);
    let line = &text[prev.clone()];
    let prefix = Prefix::of(line);
    match prefix.block {
        // A row is never split (it would break the table): the newline goes,
        // and a row is added under it; on an empty last row, the table ends.
        Block::Table => {
            let rest = line_at(text, n + 1);
            let row = format!("{line}{}", &text[rest.clone()]);
            let is_last = text[rest.end..]
                .strip_prefix('\n')
                .is_none_or(|after| !is_row(after.split('\n').next().unwrap_or("")));
            let empty =
                !is_separator(&row) && cells(&row).iter().all(|c| row[c.clone()].trim().is_empty());
            // Ends the table with a blank line: a line of text right under
            // it would be a row.
            if empty && is_last {
                return Some(replace(
                    text,
                    prev.start..rest.end,
                    "\n",
                    (prev.start + 1, prev.start + 1),
                ));
            }
            let blank = row_text(&vec![String::new(); cells(&row).len().max(1)]);
            // In the header: under its separator, not between them.
            let separator = text[rest.end..]
                .strip_prefix('\n')
                .map(|after| after.split('\n').next().unwrap_or(""))
                .filter(|next| is_separator(next));
            let (kept, end) = match separator {
                Some(sep) => (format!("{row}\n{sep}"), rest.end + 1 + sep.len()),
                None => (row, rest.end),
            };
            let at = prev.start + kept.len() + 1 + 2;
            Some(replace(
                text,
                prev.start..end,
                &format!("{kept}\n{blank}"),
                (at, at),
            ))
        }
        _ => continue_item(text, n, prev),
    }
}

/// Enter at `n` (a newline, in `text`) after the line `prev`: the new line
/// repeats its prefix: quotes (nested too), then a list marker (the next
/// number, an unchecked box), else its indent. On an empty item, a list in
/// a quote ends and leaves the quote; anything else ends as a blank line
/// (else the next text would join the item: markdown's lazy continuation).
fn continue_item(text: &str, n: usize, prev: Range<usize>) -> Option<Edit> {
    let line = &text[prev.clone()];
    let mut quoted = 0;
    loop {
        let rest = &line[quoted..];
        let skip = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        let Some(after) = rest[skip..].strip_prefix('>') else {
            break;
        };
        quoted += skip + 1 + usize::from(after.starts_with(' '));
    }
    let (quotes, inner) = line.split_at(quoted);
    let item = Prefix::of(inner);
    let indent = &inner[..item.indent];
    let marker = match item.block {
        Block::Bullet | Block::Numbered | Block::Task(_) => {
            let marker = &inner[item.indent..item.len];
            Some(match item.block {
                Block::Numbered => {
                    let digits: String = marker.chars().take_while(char::is_ascii_digit).collect();
                    let delim = &marker[digits.len()..];
                    format!("{indent}{}{delim}", digits.parse::<u64>().unwrap_or(0) + 1)
                }
                Block::Task(_) => format!("{indent}{}[ ] ", &marker[..2]),
                _ => format!("{indent}{marker}"),
            })
        }
        _ => None,
    };
    let content = &inner[if marker.is_some() {
        item.len
    } else {
        item.indent
    }..];
    if content.trim().is_empty() {
        return match (&marker, quotes.is_empty()) {
            // A plain (or blank) line: nothing to go on with.
            (None, true) => None,
            (Some(_), false) => {
                let at = prev.start + quotes.len();
                Some(replace(text, prev.start..n + 1, quotes, (at, at)))
            }
            _ => Some(replace(
                text,
                prev.clone(),
                "",
                (prev.start + 1, prev.start + 1),
            )),
        };
    }
    let next = format!("{quotes}{}", marker.as_deref().unwrap_or(indent));
    if next.is_empty() {
        return None;
    }
    let at = n + 1 + next.len();
    Some(replace(text, n + 1..n + 1, &next, (at, at)))
}
