//! Makes words in the C# code of a script into links, and says what they mean when the mouse is on them.
use crate::colors::Colored;
use gpui::{App, Task, Window};
use gpui_component::input::{DefinitionProvider, HoverProvider, Rope, RopeExt};
use lsp_types::{Hover, HoverContents, LocationLink, MarkupContent, MarkupKind};
use rpfgame::links::{self, Link};
use rpfgame::{FileId, Lists};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

/// What the code of one script knows about the others.
pub struct Around {
    pub modules: HashMap<String, FileId>,
    pub types: HashMap<String, FileId>,
    pub lists: Arc<Lists>,
}

pub struct Helper {
    pub text: Arc<Colored>,
    pub around: Arc<Around>,
    pub is_on: Rc<Cell<bool>>,
    /// The link under the mouse, and the place of the mouse in the text.
    pub found: Rc<RefCell<Option<(Link, usize)>>>,
}

/// The line around a place in the text, and where it starts.
fn line_at(text: &str, at: usize) -> Option<(usize, &str)> {
    let before = text.get(..at)?;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    Some((start, &text[start..at + text[at..].find('\n').unwrap_or(text.len() - at)]))
}

fn range_in(text: &Rope, range: Range<usize>) -> lsp_types::Range {
    lsp_types::Range { start: text.offset_to_position(range.start), end: text.offset_to_position(range.end) }
}

impl Helper {
    fn says(&self, at: usize) -> Option<(Range<usize>, String)> {
        let (start, line) = line_at(&self.text.text, at)?;
        let (range, text) = match links::native_at(line, at - start) {
            Some((range, space, name)) => {
                let others = self.around.lists.other_names(space, name);
                let list: Vec<String> = others.iter().map(|(name, from)| format!("* `{name}` {from}")).collect();
                let title = if name.starts_with("_0x") { "This native has no known name. It may be:" } else { "Other names for this native" };
                (range, (!list.is_empty()).then(|| format!("{title}\n\n{}", list.join("\n")))?)
            }
            None => links::meaning_at(line, at - start)?,
        };
        Some((start + range.start..start + range.end, text))
    }

    fn link(&self, at: usize) -> Option<(Range<usize>, Link)> {
        let (start, line) = line_at(&self.text.text, at)?;
        let (range, link) = links::link_at(line, at - start, &|s| self.around.modules.contains_key(s), &|t| self.around.types.contains_key(t))?;
        Some((start + range.start..start + range.end, link))
    }
}

impl HoverProvider for Helper {
    fn hover(&self, text: &Rope, at: usize, _: &mut Window, _: &mut App) -> Task<anyhow::Result<Option<Hover>>> {
        let hover = self.says(at).map(|(range, value)| Hover { contents: HoverContents::Markup(MarkupContent { kind: MarkupKind::Markdown, value }), range: Some(range_in(text, range)) });
        Task::ready(Ok(hover))
    }
}

impl DefinitionProvider for Helper {
    fn definitions(&self, text: &Rope, at: usize, _: &mut Window, _: &mut App) -> Task<anyhow::Result<Vec<LocationLink>>> {
        let found = self.link(at).filter(|_| self.is_on.get());
        let list = found.as_ref().and_then(|(range, _)| {
            let here = range_in(text, range.clone());
            // where it goes is only looked up after a click
            Some(LocationLink { origin_selection_range: Some(here), target_uri: "rpf9:link".parse().ok()?, target_range: here, target_selection_range: here })
        });
        *self.found.borrow_mut() = found.map(|f| (f.1, at));
        Task::ready(Ok(list.into_iter().collect()))
    }
}
