use crate::ui;
use gpui::{prelude::*, *};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::theme::ActiveTheme;
use gpui_component::{Disableable, Sizable, h_flex, v_flex};
use rpfgame::{FileId, Game, TextureInfo};
use std::sync::Arc;

/// Where the pictures come from.
pub enum Source {
    Game(Arc<Game>, FileId),
    /// Ready pictures, in BGRA.
    Ready(Vec<Arc<RenderImage>>),
}

/// The textures of one file.
pub struct TextureView {
    source: Source,
    list: Vec<TextureInfo>,
    at: usize,
    layer: u32,
    level: u32,
    image: Option<Arc<RenderImage>>,
    is_actual: bool,
    error: Option<SharedString>,
    task: Option<Task<()>>,
}

impl TextureView {
    pub fn new(source: Source, list: Vec<TextureInfo>, window: &mut Window, cx: &mut Context<Self>) -> TextureView {
        let mut this = TextureView { source, list, at: 0, layer: 0, level: 0, image: None, is_actual: false, error: None, task: None };
        this.show(window, cx);
        this
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        let (game, file) = match &self.source {
            Source::Ready(list) => {
                self.image = list.get(self.at).cloned();
                return cx.notify();
            }
            Source::Game(game, file) => (game.clone(), file.clone()),
        };
        let (at, layer, level) = (self.at as u32, self.layer, self.level);
        let work = cx.background_executor().spawn(async move {
            rpfgame::guard(|| {
                let p = game.texture(&file, at, layer, level)?;
                Ok(if p.is_png { ui::read_image(&p.bytes) } else { Some((p.width, p.height, ui::swap(p.bytes))) })
            })
        });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(found) => {
                        let new = found.and_then(|(w, h, pixels)| ui::picture(w, h, pixels));
                        if let Some(old) = std::mem::replace(&mut this.image, new) {
                            cx.drop_image(old, Some(window));
                        }
                    }
                    Err(why) => this.error = Some(format!("{why:#}").into()),
                }
                cx.notify();
            });
        }));
    }

    fn pick(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        (self.at, self.layer, self.level) = (at, 0, 0);
        self.show(window, cx);
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Source::Ready(list) = &mut self.source {
            self.image = None;
            list.drain(..).for_each(|old| cx.drop_image(old, Some(&mut *window)));
        }
        if let Some(old) = self.image.take() {
            cx.drop_image(old, Some(window));
        }
    }

    fn steps(&self, id: &'static str, name: &str, at: u32, count: u32, cx: &mut Context<Self>, set: impl Fn(&mut Self, u32) + Copy + 'static) -> Option<Div> {
        (count > 1).then(|| {
            let button = |label: &'static str, to: u32| {
                Button::new((id, to as usize + if label == "+" { 1000 } else { 0 })).xsmall().ghost().label(label).disabled(to >= count).on_click(cx.listener(move |this, _, window, cx| {
                    set(this, to);
                    this.show(window, cx);
                }))
            };
            h_flex().gap_1().child(button("−", at.wrapping_sub(1))).child(format!("{name} {} of {count}", at + 1)).child(button("+", at + 1))
        })
    }
}

impl Render for TextureView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.list.get(self.at);
        let (levels, layers) = t.map_or((1, 1), |t| (t.levels, t.layers));
        let facts = t.map(|t| format!("{} × {}  {}", t.width, t.height, t.format)).unwrap_or_default();
        let image = self.image.clone().map(|i| {
            let size = i.size(0);
            let image = img(i);
            if self.is_actual { image.w(px(size.width.0 as f32)).h(px(size.height.0 as f32)).flex_none() } else { image.max_w_full().max_h_full().object_fit(ObjectFit::Contain) }
        });
        let list = (self.list.len() > 1).then(|| {
            uniform_list(
                "textures",
                self.list.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            let t = &this.list[i];
                            h_flex()
                                .id(i)
                                .h(px(26.))
                                .px_2()
                                .gap_2()
                                .text_sm()
                                .cursor_pointer()
                                .when(i == this.at, |d| d.bg(cx.theme().list_active))
                                .hover(|d| d.bg(cx.theme().list_hover))
                                .child(div().flex_1().min_w_0().truncate().child(SharedString::from(t.name.clone())))
                                .child(div().text_xs().text_color(cx.theme().muted_foreground).child(format!("{}×{}", t.width, t.height)))
                                .on_click(cx.listener(move |this, _, window, cx| this.pick(i, window, cx)))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .flex_none()
            .w(px(230.))
            .h_full()
            .border_r_1()
            .border_color(cx.theme().border)
        });
        v_flex()
            .size_full()
            .child(
                ui::bar(cx)
                    .child(Button::new("actual").small().ghost().label(if self.is_actual { "Fit in window" } else { "Actual size" }).on_click(cx.listener(|this, _, _, cx| {
                        this.is_actual = !this.is_actual;
                        cx.notify();
                    })))
                    .children(self.steps("level", "Size", self.level, levels, cx, |this, to| this.level = to))
                    .children(self.steps("layer", "Layer", self.layer, layers, cx, |this, to| this.layer = to))
                    .child(div().flex_1())
                    .child(div().text_color(cx.theme().muted_foreground).child(facts)),
            )
            .child(
                h_flex().flex_1().min_h_0().w_full().items_start().children(list).child(
                    div().id("picture").flex_1().h_full().min_w_0().p_3().overflow_scroll().flex().items_center().justify_center().children(image).children(self.error.clone().map(|e| ui::message(e, cx))),
                ),
            )
    }
}
