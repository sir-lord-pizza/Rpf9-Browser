//! The list of files in the middle.
use crate::ui;
use gpui::{prelude::*, *};
use gpui_component::table::{Column, ColumnSort, TableDelegate, TableState};
use gpui_component::theme::ActiveTheme;
use gpui_component::{Icon, Sizable, h_flex};
use rpfgame::{Item, Kind};
use std::sync::Arc;

pub struct Files {
    all: Vec<Item>,
    /// The places in `all` that fit the filter, in the order of the list.
    shown: Vec<u32>,
    filter: String,
    sort: Option<(usize, bool)>,
    pub empty: SharedString,
}

pub fn icon(kind: Kind, ext: &str) -> Icon {
    let name = match kind {
        Kind::Folder => "folder",
        Kind::Archive => "archive",
        Kind::Store => "layers",
        Kind::File => match ext {
            "ztd" | "dds" | "png" | "jpg" => "image",
            "zdr" | "zdd" | "zft" | "zvert" | "zbn" | "zsm" => "box",
            "awc" => "music",
            "bk2" | "bik" => "film",
            "zscript" => "file-code",
            _ => "file",
        },
    };
    Icon::default().path(format!("icons/{name}.svg"))
}

impl Files {
    pub fn new() -> Files {
        Files { all: Vec::new(), shown: Vec::new(), filter: String::new(), sort: None, empty: "Open the game folder to start.".into() }
    }

    pub fn set(&mut self, items: Vec<Item>) {
        self.empty = "There is nothing here.".into();
        self.all = items;
        self.arrange();
    }

    pub fn set_filter(&mut self, filter: &str) {
        self.filter = filter.trim().to_lowercase();
        self.arrange();
    }

    pub fn get(&self, row: usize) -> Option<&Item> {
        self.all.get(*self.shown.get(row)? as usize)
    }

    pub fn counts(&self) -> (usize, usize) {
        (self.shown.len(), self.all.len())
    }

    /// The files that the filter shows.
    pub fn shown(&self) -> Vec<Item> {
        self.shown.iter().map(|i| self.all[*i as usize].clone()).collect()
    }

    fn arrange(&mut self) {
        let all = &self.all;
        self.shown = (0..all.len() as u32).filter(|i| self.filter.is_empty() || all[*i as usize].name.to_lowercase().contains(&self.filter)).collect();
        let Some((column, down)) = self.sort else { return };
        self.shown.sort_by(|a, b| {
            let (a, b) = (&all[*a as usize], &all[*b as usize]);
            let order = match column {
                1 => a.ext().cmp(b.ext()),
                2 => a.size.cmp(&b.size),
                _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            };
            // folders stay on top
            (a.kind == Kind::File).cmp(&(b.kind == Kind::File)).then(if down { order.reverse() } else { order })
        });
    }
}

impl TableDelegate for Files {
    fn columns_count(&self, _: &App) -> usize {
        3
    }

    fn rows_count(&self, _: &App) -> usize {
        self.shown.len()
    }

    fn column(&self, at: usize, _: &App) -> Column {
        match at {
            0 => Column::new("name", "Name").width(px(360.)).sortable(),
            1 => Column::new("type", "Type").width(px(80.)).sortable(),
            _ => Column::new("size", "Size").width(px(90.)).text_right().sortable(),
        }
    }

    fn perform_sort(&mut self, column: usize, sort: ColumnSort, _: &mut Window, cx: &mut Context<TableState<Self>>) {
        self.sort = match sort {
            ColumnSort::Default => None,
            ColumnSort::Ascending => Some((column, false)),
            ColumnSort::Descending => Some((column, true)),
        };
        self.arrange();
        cx.notify();
    }

    fn render_td(&mut self, row: usize, column: usize, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        let Some(item) = self.get(row) else { return div() };
        let muted = cx.theme().muted_foreground;
        match column {
            0 => h_flex()
                .gap_2()
                .min_w_0()
                .child(icon(item.kind, &item.ext().to_lowercase()).small().text_color(if item.kind == Kind::File { muted } else { cx.theme().primary }))
                .child(div().min_w_0().truncate().child(SharedString::from(item.name.clone()))),
            1 => div().text_color(muted).child(if item.kind == Kind::Folder { "folder".to_owned() } else { item.ext().to_owned() }),
            _ => div().w_full().text_right().text_color(muted).child(if item.size > 0 { ui::size(item.size) } else { String::new() }),
        }
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        ui::message(if self.all.is_empty() { self.empty.clone() } else { "No file here fits the filter.".into() }, cx)
    }
}

/// The result of a search, in the same kind of list.
pub struct Hits(pub Vec<Arc<rpfgame::Hit>>);

impl TableDelegate for Hits {
    fn columns_count(&self, _: &App) -> usize {
        2
    }

    fn rows_count(&self, _: &App) -> usize {
        self.0.len()
    }

    fn column(&self, at: usize, _: &App) -> Column {
        if at == 0 { Column::new("path", "File").width(px(330.)) } else { Column::new("match", "Found").width(px(420.)) }
    }

    fn render_td(&mut self, row: usize, column: usize, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        let Some(hit) = self.0.get(row) else { return div() };
        let muted = cx.theme().muted_foreground;
        if column == 0 {
            return h_flex().gap_2().min_w_0().child(icon(hit.item.kind, hit.item.ext()).small().text_color(muted)).child(div().min_w_0().truncate().child(SharedString::from(hit.path.clone())));
        }
        let first = hit.matches.first().map(|m| if m.line > 0 { format!("{}: {}", m.line, m.preview) } else { m.preview.clone() });
        let more = match hit.matches.len() {
            0 | 1 => String::new(),
            n => format!("{n}{} times  ", if hit.more { "+" } else { "" }),
        };
        h_flex().min_w_0().text_color(muted).child(div().text_color(cx.theme().primary).flex_none().child(more)).child(div().min_w_0().truncate().font_family(ui::MONO).text_xs().child(first.unwrap_or_default()))
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        ui::message("Type what you look for and press Enter.", cx)
    }
}
