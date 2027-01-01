//! The signs of a font in a menu.
use crate::gfx_file::Menu;
use crate::ui::{self, *};
use gpui::{prelude::*, *};
use gpui_component::Sizable;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use rpfgfx::draw::draw_glyph;
use rpfgfx::swf::{Font, Kind};
use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

const TILE: f32 = 70.;
const TILE_ROW: f32 = 84.;
const SIGN: (f32, f32) = (44., 48.);
const KEPT: usize = 1500;

pub struct FontView {
    menu: Arc<Menu>,
    id: u32,
    find: Entity<InputState>,
    /// The places of the signs in the font that fit what is typed.
    shown: Vec<usize>,
    images: HashMap<usize, Option<Arc<RenderImage>>>,
    scroll: UniformListScrollHandle,
    width: Rc<Cell<Pixels>>,
    _find: Subscription,
}

impl FontView {
    pub fn new(menu: Arc<Menu>, id: u32, window: &mut Window, cx: &mut Context<Self>) -> FontView {
        let find = cx.new(|cx| InputState::new(window, cx).placeholder("Type characters to find them"));
        let changes = cx.subscribe(&find, |this: &mut Self, _, e: &InputEvent, cx| {
            if let InputEvent::Change = e {
                this.arrange(cx);
            }
        });
        let mut this = FontView { menu, id, find, shown: Vec::new(), images: HashMap::new(), scroll: UniformListScrollHandle::new(), width: Rc::default(), _find: changes };
        this.arrange(cx);
        this
    }

    fn font(&self) -> Option<&Font> {
        match &self.menu.item(self.id)?.kind {
            Kind::Font(f) => Some(f),
            _ => None,
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let wanted: Vec<u32> = self.find.read(cx).value().chars().map(u32::from).collect();
        let shown = self.font().map(|f| f.codes.iter().enumerate().filter(|c| wanted.is_empty() || wanted.contains(&(*c.1 as u32))).map(|c| c.0).collect());
        self.shown = shown.unwrap_or_default();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn rows(&mut self, range: Range<usize>, columns: usize, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        let here: Vec<usize> = self.shown.iter().copied().skip(range.start * columns).take(range.len() * columns).collect();
        if self.images.len() > KEPT {
            let gone: Vec<usize> = self.images.keys().copied().filter(|i| !here.contains(i)).collect();
            for image in gone.into_iter().filter_map(|i| self.images.remove(&i)).flatten() {
                cx.drop_image(image, Some(&mut *window));
            }
        }
        let dots = window.scale_factor();
        let menu = self.menu.clone();
        let Some(Kind::Font(font)) = menu.item(self.id).map(|c| &c.kind) else { return Vec::new() };
        for i in &here {
            self.images.entry(*i).or_insert_with(|| {
                let sign = draw_glyph(&font.glyph(*i).ok()?, (SIGN.0 * dots) as u32, (SIGN.1 * dots) as u32)?;
                ui::picture(sign.width(), sign.height(), ui::swap(sign.take_demultiplied()))
            });
        }
        here.chunks(columns).map(|line| row().h(px(TILE_ROW)).pl(px(12.)).pt(px(6.)).items_start().gap(px(6.)).children(line.iter().map(|i| self.tile(*i, font.codes[*i])))).collect()
    }

    fn tile(&self, i: usize, code: u16) -> impl IntoElement + use<> {
        let image = self.images.get(&i).cloned().flatten();
        column()
            .id(("sign", i))
            .flex_none()
            .w(px(64.))
            .h(px(78.))
            .p(px(4.))
            .items_center()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(BG_2))
            .tooltip(tip(format!("U+{code:04X}")))
            .child(div().w(px(SIGN.0)).h(px(SIGN.1)).children(image.map(|i| img(i).size_full())))
            .child(muted(char::from_u32(code as u32).map_or(String::new(), String::from)).h(px(16.)).text_size(px(11.)).text_color(rgb(FG_3)))
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for image in self.images.drain().filter_map(|i| i.1) {
            cx.drop_image(image, Some(&mut *window));
        }
    }
}

impl Render for FontView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (width, view) = (self.width.clone(), cx.entity());
        let measure = canvas(
            move |bounds, window, cx| {
                if width.replace(bounds.size.width) != bounds.size.width {
                    window.defer(cx, move |_, cx| view.update(cx, |_, cx| cx.notify()));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let all = self.font().map_or(0, |f| f.codes.len());
        let columns = (((f32::from(self.width.get()) - 24.) / TILE) as usize).max(1);
        let draw = cx.processor(move |this: &mut Self, range, window, cx| this.rows(range, columns, window, cx));
        column()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(bar().child(muted(if all > 0 { format!("{} characters", ui::count(all)) } else { "No characters. The game takes this font from its shared font file.".into() })).child(grow()).child(div().w(px(220.)).child(Input::new(&self.find).small().cleanable(true))))
            .child(div().relative().flex_1().min_h_0().w_full().child(measure).child(uniform_list("signs", self.shown.len().div_ceil(columns), draw).track_scroll(&self.scroll).size_full()).vertical_scrollbar(&self.scroll))
    }
}
