use crate::render::{Camera, Gpu, Looks, Renderer};
use crate::scene::{Scene, Shape};
use crate::settings::Settings;
use crate::ui::{self, *};
use gpui::{prelude::*, *};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Everything that is ready before the view opens.
pub struct Loaded {
    renderer: Renderer,
    camera: Camera,
    facts: String,
    legend: Vec<(u16, u32, usize)>,
    note: String,
    glb: Arc<Vec<u8>>,
}

impl Loaded {
    /// Slow, so not for the thread of the window.
    pub fn read(glb: Vec<u8>, missing: Option<(usize, usize)>) -> anyhow::Result<Loaded> {
        let scene = Scene::read(&glb)?;
        let size = scene.high - scene.low;
        let mut facts = vec![format!("{} triangles", ui::count(scene.count(Shape::Triangles)))];
        if scene.count(Shape::Lines) > 0 {
            facts.push(format!("{} lines", ui::count(scene.count(Shape::Lines))));
        }
        facts.push(format!("{:.2} × {:.2} × {:.2} m", size.x, size.z, size.y));
        if let Some((found, all)) = missing.filter(|m| m.1 > 0) {
            facts.push(format!("{found} of {all} textures"));
        }
        Ok(Loaded { renderer: Renderer::new(Gpu::get()?, &scene), camera: Camera::new(&scene), legend: scene.legend(), facts: facts.join("  ·  "), note: scene.note, glb: Arc::new(glb) })
    }
}

/// A model that you can turn with the mouse.
pub struct ModelView {
    renderer: Arc<Mutex<Renderer>>,
    camera: Camera,
    start: Camera,
    looks: Looks,
    image: Option<Arc<RenderImage>>,
    /// Where the picture is in the window.
    area: Rc<Cell<Bounds<Pixels>>>,
    drawn: Size<Pixels>,
    held: Option<Point<Pixels>>,
    is_drawing: bool,
    is_old: bool,
    facts: SharedString,
    /// The number, the color and the triangles of each material of a collision shape.
    legend: Vec<(u16, u32, usize)>,
    note: SharedString,
    error: Option<SharedString>,
    glb: Arc<Vec<u8>>,
    name: String,
}

impl ModelView {
    pub fn new(loaded: Loaded, name: String, _: &mut Context<Self>) -> ModelView {
        ModelView {
            renderer: Arc::new(Mutex::new(loaded.renderer)),
            camera: loaded.camera,
            start: loaded.camera,
            looks: Settings::load().looks,
            image: None,
            area: Rc::default(),
            drawn: Size::default(),
            held: None,
            is_drawing: false,
            is_old: false,
            facts: loaded.facts.into(),
            legend: loaded.legend,
            note: loaded.note.into(),
            error: None,
            glb: loaded.glb,
            name,
        }
    }

    /// Asks for a new picture. While the graphics card is busy, the newest camera waits for its turn.
    fn draw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_drawing {
            self.is_old = true;
            return;
        }
        let size = self.area.get().size;
        if size.width < px(2.) || size.height < px(2.) {
            return;
        }
        (self.is_drawing, self.is_old, self.drawn) = (true, false, size);
        let scale = window.scale_factor();
        let (width, height) = ((f32::from(size.width) * scale) as u32, (f32::from(size.height) * scale) as u32);
        let (renderer, camera, looks) = (self.renderer.clone(), self.camera, self.looks);
        let work = cx.background_executor().spawn(async move { renderer.lock().unwrap_or_else(|e| e.into_inner()).draw(&camera, looks, width, height) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_drawing = false;
                match result {
                    Ok(p) => {
                        let new = ui::picture(p.width, p.height, p.pixels);
                        if let Some(old) = std::mem::replace(&mut this.image, new) {
                            cx.drop_image(old, Some(window));
                        }
                    }
                    Err(why) => this.error = Some(format!("{why:#}").into()),
                }
                if this.is_old {
                    this.draw(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn change(&mut self, window: &mut Window, cx: &mut Context<Self>, work: impl FnOnce(&mut Self)) {
        work(self);
        self.draw(window, cx);
    }

    fn switch(&self, id: &'static str, label: &'static str, is_on: bool, cx: &mut Context<Self>, work: impl Fn(&mut Looks) + 'static) -> Stateful<Div> {
        check(id, label, is_on).on_click(cx.listener(move |this, _, window, cx| {
            this.change(window, cx, |this| work(&mut this.looks));
            let looks = this.looks;
            Settings::change(|s| s.looks = looks);
        }))
    }

    fn legend(&self) -> Option<Stateful<Div>> {
        let line = |(id, color, count): &(u16, u32, usize)| {
            let unit = if *count == 1 { "triangle" } else { "triangles" };
            row().gap(px(8.)).child(div().flex_none().size(px(12.)).rounded(px(3.)).bg(rgb(*color))).child(div().font_family(MONO).child(format!("0x{id:04X}"))).child(muted(format!("{} {unit}", ui::count(*count))))
        };
        (!self.legend.is_empty()).then(|| {
            column()
                .id("legend")
                .absolute()
                .top(px(10.))
                .left(px(10.))
                .max_h(relative(0.9))
                .overflow_y_scroll()
                .occlude()
                .gap(px(2.))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(LINE))
                .bg(rgba(0x13111ad9))
                .text_size(px(11.5))
                .tooltip(tip("Each color is one material, such as stone or wood. The game has names for its materials, but it is not known which number belongs to which name."))
                .child(div().font_weight(FontWeight::BOLD).child("Materials"))
                .children(self.legend.iter().map(line))
        })
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(old) = self.image.take() {
            cx.drop_image(old, Some(window));
        }
    }
}

impl Render for ModelView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (area, view) = (self.area.clone(), cx.entity());
        let measure = canvas(
            move |bounds, window, cx| {
                area.set(bounds);
                if view.read(cx).drawn != bounds.size {
                    let view = view.clone();
                    window.defer(cx, move |window, cx| view.update(cx, |this, cx| this.draw(window, cx)));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let picture = div()
            .id("model")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .cursor_grab()
            .child(measure)
            .children(self.image.clone().map(|i| img(i).absolute().size_full().object_fit(ObjectFit::Fill)))
            .children(self.error.clone().map(|e| message(e)))
            .children(self.legend())
            .on_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, _, _| this.held = Some(e.position)))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, window, cx| {
                let (Some(from), Some(button)) = (this.held, e.pressed_button) else {
                    this.held = None;
                    return;
                };
                let by = e.position - from;
                this.held = Some(e.position);
                let (x, y) = (f32::from(by.x), f32::from(by.y));
                let height = f32::from(this.area.get().size.height).max(1.0);
                this.change(window, cx, |this| if button == MouseButton::Left && !e.modifiers.shift { this.camera.orbit(x / height, y / height) } else { this.camera.pan(x / height, y / height) });
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| {
                let steps = wheel_steps(&e.delta) * if e.modifiers.secondary(cx) { 0.2 } else { 1.0 };
                this.change(window, cx, |this| this.camera.zoom(steps));
            }));
        let looks = self.looks;
        column()
            .size_full()
            .child(
                bar().gap(px(14.))
                    .child(self.switch("textures", "Textures", looks.textures, cx, |l| l.textures = !l.textures))
                    .child(self.switch("wireframe", "Wireframe", looks.wireframe, cx, |l| l.wireframe = !l.wireframe))
                    .child(self.switch("grid", "Grid", looks.grid, cx, |l| l.grid = !l.grid))
                    .child(self.switch("axes", "Axes", looks.axes, cx, |l| l.axes = !l.axes).tooltip(tip("Red is X, green is Y and blue is Z, which is up. The bright half is the positive direction.")))
                    .child(btn("fit-model", "Fit").icon("fit").small().ghost().on_click(cx.listener(|this, _, window, cx| this.change(window, cx, |this| this.camera = this.start))))
                    .child(div().flex_1())
                    .child(btn("glb", "Save as .glb").icon("download").small().tip("A 3D model that Blender and most other programs can open").on_click(cx.listener(|this, _, window, cx| {
                        let glb = this.glb.clone();
                        ui::save_as(&format!("{}.glb", this.name), move || Ok(glb.to_vec()), window, cx);
                    }))),
            )
            .child(picture)
            .child(
                foot()
                    .h_auto()
                    .py(px(4.))
                    .flex_wrap()
                    .justify_between()
                    .child(div().max_w_full().child(if self.note.is_empty() { self.facts.clone() } else { format!("{}  ·  {}", self.facts, self.note).into() }))
                    .child(format!("Drag to turn, right drag to move, scroll to zoom, hold {CTRL} to zoom slowly")),
            )
    }
}

/// A browser counts one step of the wheel as 100 pixels, and Windows as 3 lines.
pub fn wheel_steps(delta: &ScrollDelta) -> f32 {
    match delta {
        ScrollDelta::Pixels(by) => f32::from(by.y) / 100.0,
        ScrollDelta::Lines(by) => by.y / 3.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn a_step_of_the_wheel_is_the_same_as_in_a_browser() {
        assert_eq!(wheel_steps(&ScrollDelta::Lines(point(0.0, 3.0))), 1.0);
        assert_eq!(wheel_steps(&ScrollDelta::Pixels(point(px(0.0), px(-100.0)))), -1.0);
    }
}
