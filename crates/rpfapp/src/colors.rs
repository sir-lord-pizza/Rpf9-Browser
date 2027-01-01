//! Gives the text of a file the colors of the website. It only looks at what is on the screen, so the size of the file does
//! not matter.
use crate::ui::*;
use gpui::{FontStyle, HighlightStyle, SharedString, UnderlineStyle, Window, px, rgb};
use gpui_component::input::{EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, Rope};
use std::ops::Range;
use std::sync::Arc;

// the word lists of CodeMirror, which the website uses
const CSHARP: &str = " abstract as async await base break case catch checked class const continue default delegate do else enum event explicit extern finally fixed for foreach goto if implicit in init interface internal is lock namespace new operator out override params private protected public readonly record ref required return sealed sizeof stackalloc static struct switch this throw try typeof unchecked unsafe using virtual void volatile while add alias ascending descending dynamic from get global group into join let orderby partial remove select set value var yield ";
const CSHARP_TYPES: &str = " Action Boolean Byte Char DateTime DateTimeOffset Decimal Double Func Guid Int16 Int32 Int64 Object SByte Single String Task TimeSpan UInt16 UInt32 UInt64 bool byte char decimal double short int long object sbyte float string ushort uint ulong ";
const SCRIPT: &str = " break case catch class const continue debugger default delete do else export extends finally for from function if import in instanceof interface let new of return static super switch this throw try type typeof var void while with yield async await ";
const FLASH: &str = " break case catch class const continue default delete do each else extends final finally for function get if implements import in instanceof interface internal namespace new override package private protected public return set static super switch this throw try typeof use var void while with ";
const LUA: &str = " and break do else elseif end for function goto if in local not or repeat return then until while ";
const SQL: &str = " select from where insert update delete create table into values and or not join on as order by group having limit drop alter index primary key set distinct union ";
const SHELL: &str = " if then do else elif while until for in esac fi done case break continue export function return set ";
const ATOMS: &str = " true false null nil undefined True False None ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Plain,
    Xml,
    Json,
    CSharp,
    Script,
    Flash,
    Css,
    Lua,
    Ini,
    Yaml,
    Sql,
    Shell,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Color {
    Plain,
    /// Tags and keywords.
    Word,
    /// Attributes and the keys of JSON.
    Key,
    Text,
    Number,
    Comment,
    Sign,
    Type,
}

impl Color {
    fn style(self) -> HighlightStyle {
        let color = match self {
            Color::Plain => return HighlightStyle::default(),
            Color::Word => 0xff79b4,
            Color::Key => TEAL,
            Color::Text => 0xffd27d,
            Color::Number => 0xb79cff,
            Color::Comment => 0x6f6782,
            Color::Sign => FG_2,
            Color::Type => 0x7fc8ff,
        };
        HighlightStyle { color: Some(rgb(color).into()), font_style: (self == Color::Comment).then_some(FontStyle::Italic), ..HighlightStyle::default() }
    }
}

impl Lang {
    /// By the kind of text that a reader gives, the end of the name, and the start of the text.
    pub fn of(kind: &str, ext: &str, head: &str) -> Lang {
        match (kind, ext) {
            ("csharp", _) | (_, "cs") => Lang::CSharp,
            ("asm", _) => Lang::Plain,
            ("xml", _) | (_, "xml" | "meta" | "svg" | "manifest" | "config" | "props" | "vcxproj" | "html" | "htm") => Lang::Xml,
            ("json", _) | (_, "json") => Lang::Json,
            (_, "js" | "mjs" | "ts") => Lang::Script,
            (_, "css") => Lang::Css,
            (_, "lua") => Lang::Lua,
            (_, "ini" | "cfg" | "conf" | "toml") => Lang::Ini,
            (_, "yaml" | "yml") => Lang::Yaml,
            (_, "sql") => Lang::Sql,
            (_, "sh" | "bat" | "ps1") => Lang::Shell,
            _ if head.trim_start().starts_with('<') => Lang::Xml,
            _ if head.trim_start().starts_with(['{', '[']) => Lang::Json,
            _ => Lang::Plain,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Lang::Plain => "Text",
            Lang::Xml => "XML",
            Lang::Json => "JSON",
            Lang::CSharp => "C#",
            Lang::Script => "JavaScript",
            Lang::Flash => "ActionScript",
            Lang::Css => "CSS",
            Lang::Lua => "Lua",
            Lang::Ini => "INI",
            Lang::Yaml => "YAML",
            Lang::Sql => "SQL",
            Lang::Shell => "Shell",
        }
    }

    /// The words, and the start and both ends of comments.
    fn rules(self) -> (&'static str, &'static [&'static str], Option<(&'static str, &'static str)>) {
        let block = Some(("/*", "*/"));
        match self {
            Lang::CSharp => (CSHARP, &["//"], block),
            Lang::Script => (SCRIPT, &["//"], block),
            Lang::Flash => (FLASH, &["//"], block),
            Lang::Css => ("", &[], block),
            Lang::Lua => (LUA, &["--"], Some(("--[[", "]]"))),
            Lang::Sql => (SQL, &["--"], block),
            Lang::Shell => (SHELL, &["#"], None),
            Lang::Ini => ("", &["#", ";"], None),
            Lang::Yaml => ("", &["#"], None),
            Lang::Plain | Lang::Xml | Lang::Json => ("", &[], None),
        }
    }
}

type Parts = Vec<(Range<usize>, Color)>;

fn until(text: &str, from: usize, end: &str) -> usize {
    text[from..].find(end).map_or(text.len(), |i| from + i + end.len())
}

fn while_(text: &str, from: usize, fits: impl Fn(u8) -> bool) -> usize {
    text.as_bytes()[from..].iter().position(|b| !fits(*b)).map_or(text.len(), |i| from + i)
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$' || b >= 0x80
}

/// A text in quotes, which ends with the line at the latest.
fn quoted(text: &str, from: usize) -> usize {
    let bytes = text.as_bytes();
    let (quote, mut at) = (bytes[from], from + 1);
    while at < bytes.len() {
        match bytes[at] {
            b'\n' => return at,
            b'\\' => at += 1,
            b if b == quote => return at + 1,
            _ => {}
        }
        at += 1;
    }
    text.len()
}

/// Reads one tag, comment or piece of text of XML.
fn xml(text: &str, from: usize, out: &mut Parts) -> usize {
    let rest = &text[from..];
    if !rest.starts_with('<') {
        let end = rest.find('<').map_or(text.len(), |i| from + i);
        out.push((from..end, Color::Plain));
        return end;
    }
    for (start, end) in [("<!--", "-->"), ("<?", "?>"), ("<!", ">")] {
        if rest.starts_with(start) {
            let end = until(text, from, end);
            out.push((from..end, Color::Comment));
            return end;
        }
    }
    let bytes = text.as_bytes();
    let mut at = from + if rest.starts_with("</") { 2 } else { 1 };
    out.push((from..at, Color::Sign));
    let name = while_(text, at, |b| !b.is_ascii_whitespace() && !b"<>/=\"'".contains(&b));
    out.push((at..name, Color::Word));
    at = name;
    while at < bytes.len() {
        let (end, color) = match bytes[at] {
            b'>' => {
                out.push((at..at + 1, Color::Sign));
                return at + 1;
            }
            b'<' => return at,
            b'/' | b'=' => (at + 1, Color::Sign),
            b'"' | b'\'' => (text[at + 1..].find(bytes[at] as char).map_or(text.len(), |i| at + i + 2), Color::Text),
            b if b.is_ascii_whitespace() => (while_(text, at, |b| b.is_ascii_whitespace()), Color::Plain),
            _ => (while_(text, at, |b| !b.is_ascii_whitespace() && !b"<>/=\"'".contains(&b)), Color::Key),
        };
        out.push((at..end, color));
        at = end;
    }
    at
}

fn json(text: &str, from: usize) -> (usize, Color) {
    match text.as_bytes()[from] {
        b'"' => {
            let end = quoted(text, from);
            let is_key = text[end..].trim_start_matches([' ', '\t']).starts_with(':');
            (end, if is_key { Color::Key } else { Color::Text })
        }
        b'{' | b'}' | b'[' | b']' | b',' | b':' => (from + 1, Color::Sign),
        b'-' | b'0'..=b'9' => (while_(text, from, |b| b.is_ascii_alphanumeric() || b"+-.".contains(&b)), Color::Number),
        b if b.is_ascii_alphabetic() => {
            let end = while_(text, from, |b| b.is_ascii_alphanumeric());
            (end, if ATOMS.contains(&format!(" {} ", &text[from..end])) { Color::Number } else { Color::Plain })
        }
        b if b.is_ascii_whitespace() => (while_(text, from, |b| b.is_ascii_whitespace()), Color::Plain),
        _ => (from + text[from..].chars().next().map_or(1, char::len_utf8), Color::Plain),
    }
}

/// One word, number, text or comment of a programming language.
fn code(lang: Lang, text: &str, from: usize) -> (usize, Color) {
    let (words, lines, block) = lang.rules();
    let (rest, bytes) = (&text[from..], text.as_bytes());
    let line_end = || rest.find('\n').map_or(text.len(), |i| from + i);
    let first = from == 0 || bytes[from - 1] == b'\n';
    if let Some((_, end)) = block.filter(|b| rest.starts_with(b.0)) {
        return (until(text, from + 2, end), Color::Comment);
    }
    if lines.iter().any(|l| rest.starts_with(l)) {
        return (line_end(), Color::Comment);
    }
    if first && matches!(lang, Lang::Ini | Lang::Yaml) {
        let line = &text[from..line_end()];
        if let Some(at) = line.find(if lang == Lang::Ini { '=' } else { ':' }).filter(|i| *i > 0) {
            return (from + at, if lang == Lang::Ini { Color::Key } else { Color::Number });
        }
    }
    match bytes[from] {
        b'@' if lang == Lang::CSharp && rest.starts_with("@\"") => (until(text, from + 2, "\""), Color::Text),
        b'@' if lang == Lang::CSharp => (while_(text, from + 1, is_word), Color::Comment),
        b'"' | b'\'' | b'`' => (quoted(text, from), Color::Text),
        b'0'..=b'9' => (while_(text, from, |b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_'), Color::Number),
        b if is_word(b) => {
            let end = while_(text, from, is_word);
            let word = format!(" {} ", if lang == Lang::Sql { text[from..end].to_lowercase() } else { text[from..end].to_owned() });
            let color = match () {
                _ if words.contains(&word) => Color::Word,
                _ if lang == Lang::CSharp && CSHARP_TYPES.contains(&word) => Color::Type,
                _ if ATOMS.contains(&word) => Color::Number,
                _ => Color::Plain,
            };
            (end, color)
        }
        b' ' | b'\t' => (while_(text, from, |b| b == b' ' || b == b'\t'), Color::Plain),
        _ => (from + 1, Color::Plain),
    }
}

/// A text that is ready to be shown: with the pieces that go on over more than one line, and the parts that can be folded.
pub struct Colored {
    pub text: Arc<str>,
    pub lang: Lang,
    long: Vec<Range<usize>>,
    folds: Vec<FoldRange>,
    pub lines: usize,
}

impl Colored {
    /// Goes through the whole text one time, so not for the thread of the window.
    pub fn new(text: Arc<str>, lang: Lang) -> Arc<Colored> {
        // the editor counts a line end as one character
        let text: Arc<str> = if text.contains('\r') { text.replace("\r\n", "\n").into() } else { text };
        let mut out = Colored { folds: folds(&text, lang), lines: text.bytes().filter(|b| *b == b'\n').count() + 1, long: Vec::new(), text, lang };
        let (mut at, mut parts) = (0, Vec::new());
        while lang != Lang::Plain && at < out.text.len() {
            parts.clear();
            let end = out.step(at, &mut parts);
            let is_gap = parts.len() == 1 && parts[0].1 == Color::Plain;
            if !is_gap && out.text.as_bytes()[at..end].contains(&b'\n') {
                out.long.push(at..end);
            }
            at = end;
        }
        Arc::new(out)
    }

    /// Reads the piece at `from`, and gives the place after it.
    fn step(&self, from: usize, out: &mut Parts) -> usize {
        let (end, color) = match self.lang {
            Lang::Xml => return xml(&self.text, from, out),
            Lang::Json => json(&self.text, from),
            Lang::Plain => (self.text.len(), Color::Plain),
            lang => code(lang, &self.text, from),
        };
        out.push((from..end, color));
        end
    }

    /// The colors of a part of the text, without a gap between them.
    fn parts(&self, range: &Range<usize>) -> Parts {
        let end = range.end.min(self.text.len());
        let start = range.start.min(end);
        if self.lang == Lang::Plain || start == end {
            return vec![(range.clone(), Color::Plain)];
        }
        let before = self.long.partition_point(|l| l.end <= start);
        let mut at = match self.long.get(before).filter(|l| l.start < start) {
            Some(long) => long.start,
            None => self.text.as_bytes()[..start].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1),
        };
        let mut all = Vec::new();
        while at < end {
            at = self.step(at, &mut all);
        }
        let mut out: Parts = Vec::new();
        for (r, color) in all {
            let r = r.start.max(start)..r.end.min(end);
            match out.last_mut() {
                _ if r.is_empty() => {}
                Some(last) if last.1 == color && last.0.end == r.start => last.0.end = r.end,
                _ => out.push((r, color)),
            }
        }
        if range.end > end {
            out.push((end..range.end, Color::Plain));
        }
        out
    }
}

/// What is further to the right belongs to the line above it.
fn folds(text: &str, lang: Lang) -> Vec<FoldRange> {
    if !matches!(lang, Lang::Xml | Lang::Json | Lang::CSharp) {
        return Vec::new();
    }
    let (mut out, mut open): (Vec<FoldRange>, Vec<(usize, usize)>) = (Vec::new(), Vec::new());
    let mut last = 0;
    for (i, line) in text.lines().enumerate() {
        let depth = line.len() - line.trim_start().len();
        if depth == line.len() {
            continue;
        }
        while let Some((start, _)) = open.pop_if(|o| o.1 >= depth) {
            if last > start {
                out.push(FoldRange::new(start, last));
            }
        }
        open.push((i, depth));
        last = i;
    }
    out.extend(open.into_iter().filter(|o| last > o.0).map(|o| FoldRange::new(o.0, last)));
    out.sort_by_key(|f| (f.start_line, f.end_line));
    out
}

/// Gives the colors to the editor.
pub struct Painter {
    pub text: Arc<Colored>,
    /// Natives with another name in one of these get a line under them.
    pub lists: Option<Arc<rpfgame::Lists>>,
}

impl Painter {
    fn marks(&self, range: &Range<usize>) -> Vec<Range<usize>> {
        let Some(lists) = &self.lists else { return Vec::new() };
        let text = &self.text.text;
        let start = text.as_bytes()[..range.start.min(text.len())].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        let end = text.as_bytes()[range.end.min(text.len())..].iter().position(|b| *b == b'\n').map_or(text.len(), |i| range.end + i);
        let has_other = |n: &(Range<usize>, &str, &str)| !lists.other_names(n.1, n.2).is_empty();
        rpfgame::links::natives_in(&text[start..end]).filter(has_other).map(|n| start + n.0.start..start + n.0.end).collect()
    }
}

impl InputHighlighter for Painter {
    fn language(&self) -> SharedString {
        self.text.lang.name().into()
    }

    // the text never changes
    fn update(&mut self, _: Option<InputEdit>, _: &Rope, _: bool, _: &mut Window, _: &mut gpui::Context<EditorState>) {}

    fn styles(&self, range: &Range<usize>, _: &dyn HighlightStyleResolver) -> Vec<(Range<usize>, HighlightStyle)> {
        let marks = self.marks(range);
        let line = UnderlineStyle { thickness: px(1.), color: Some(rgb(0x6cb6ff).into()), wavy: true };
        let mut out = Vec::new();
        for (r, color) in self.text.parts(range) {
            let mut at = r.start;
            for m in marks.iter().filter(|m| m.start < r.end && m.end > r.start) {
                let (from, to) = (m.start.max(r.start), m.end.min(r.end));
                out.extend((at < from).then(|| (at..from, color.style())));
                out.push((from..to, HighlightStyle { underline: Some(line), ..color.style() }));
                at = to;
            }
            out.extend((at < r.end).then(|| (at..r.end, color.style())));
        }
        out
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        self.text.folds.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(lang: Lang, text: &str) -> Vec<(String, Color)> {
        let c = Colored::new(text.into(), lang);
        c.parts(&(0..text.len())).into_iter().map(|(r, color)| (text[r].to_owned(), color)).filter(|p| p.1 != Color::Plain).collect()
    }

    fn is(list: &[(&str, Color)]) -> Vec<(String, Color)> {
        list.iter().map(|(t, c)| (t.to_string(), *c)).collect()
    }

    #[test]
    fn xml_has_the_colors_of_the_website() {
        let found = all(Lang::Xml, "<?xml?><_0xF5 type=\"a>b\">1</_0xF5><!-- x -->");
        assert_eq!(found, is(&[("<?xml?>", Color::Comment), ("<", Color::Sign), ("_0xF5", Color::Word), ("type", Color::Key), ("=", Color::Sign), ("\"a>b\"", Color::Text), (">", Color::Sign), ("</", Color::Sign), ("_0xF5", Color::Word), (">", Color::Sign), ("<!-- x -->", Color::Comment)]));
    }

    #[test]
    fn json_and_csharp_have_their_colors() {
        assert_eq!(all(Lang::Json, "{\"a\": [\"b\", -1.5, true]}"), is(&[("{", Color::Sign), ("\"a\"", Color::Key), (":", Color::Sign), ("[", Color::Sign), ("\"b\"", Color::Text), (",", Color::Sign), ("-1.5", Color::Number), (",", Color::Sign), ("true", Color::Number), ("]}", Color::Sign)]));
        assert_eq!(all(Lang::CSharp, "static int f_10(\"a\\\"b\", 0x1F) // int"), is(&[("static", Color::Word), ("int", Color::Type), ("\"a\\\"b\"", Color::Text), ("0x1F", Color::Number), ("// int", Color::Comment)]));
    }

    #[test]
    fn a_part_has_the_same_colors_as_the_whole() {
        for (lang, text) in [(Lang::Xml, "<a>\n<!-- one\ntwo é\n--><b\n c=\"d\ne\"/>\ntext\n</a>"), (Lang::CSharp, "a /* int\nint */ int\n@\"x\ny\" \"open\nreturn é;")] {
            let c = Colored::new(text.into(), lang);
            let color = |parts: &Parts, at: usize| parts.iter().find(|p| p.0.contains(&at)).map(|p| p.1);
            let whole = c.parts(&(0..text.len()));
            let mut start = 0;
            for line in text.split_inclusive('\n') {
                let range = start..start + line.len();
                let part = c.parts(&range);
                assert!(part[0].0.start == range.start && part.last().unwrap().0.end == range.end && part.windows(2).all(|w| w[0].0.end == w[1].0.start));
                assert!(range.clone().all(|i| color(&part, i) == color(&whole, i)), "{lang:?} {line:?}");
                start = range.end;
            }
        }
    }

    #[test]
    fn what_is_further_right_can_be_folded() {
        let c = Colored::new("<a>\r\n  <b>\r\n    1\r\n\r\n  </b>\r\n</a>".into(), Lang::Xml);
        assert_eq!((c.folds.iter().map(|f| (f.start_line, f.end_line)).collect::<Vec<_>>(), c.lines, c.text.contains('\r')), (vec![(0, 4), (1, 2)], 6, false));
    }

    #[test]
    fn a_strange_text_does_not_crash() {
        for lang in [Lang::Xml, Lang::Json, Lang::CSharp, Lang::Lua, Lang::Ini, Lang::Yaml, Lang::Css, Lang::Shell, Lang::Sql] {
            for text in ["", "<", "</", "<a b", "\"", "é\"é\\", "/*", "--[[", "@", "@\"", "=\n:\n", "'\\"] {
                let c = Colored::new(text.into(), lang);
                assert_eq!(c.parts(&(0..text.len())).last().map_or(0, |p| p.0.end), text.len(), "{lang:?} {text:?}");
            }
        }
    }
}
