use crate::render::{Camera, Gpu, Looks, Renderer};
use crate::scene::{Scene, Shape};
use crate::ui;
use gpui::{prelude::*, *};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::theme::ActiveTheme;
use gpui_component::{Sizable, h_flex, v_flex};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Everything that is ready before the view opens.
pub struct Loaded {
    renderer: Renderer,
    camera: Camera,
    facts: String,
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
        Ok(Loaded { renderer: Renderer::new(Gpu::get()?, &scene), camera: Camera::new(&scene), facts: facts.join("  ·  "), note: scene.note, glb: Arc::new(glb) })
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
    note: SharedString,
    error: Option<SharedString>,
    glb: Arc<Vec<u8>>,
}

impl ModelView {
    pub fn new(loaded: Loaded, _: &mut Context<Self>) -> ModelView {
        ModelView {
            renderer: Arc::new(Mutex::new(loaded.renderer)),
            camera: loaded.camera,
            start: loaded.camera,
            looks: Looks { textures: true, wireframe: false, grid: true },
            image: None,
            area: Rc::default(),
            drawn: Size::default(),
            held: None,
            is_drawing: false,
            is_old: false,
            facts: loaded.facts.into(),
            note: loaded.note.into(),
            error: None,
            glb: loaded.glb,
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

    fn switch(&self, id: &'static str, label: &'static str, is_on: bool, cx: &mut Context<Self>, work: impl Fn(&mut Looks) + 'static) -> Button {
        let button = Button::new(id).small().label(label);
        let button = if is_on { button.primary() } else { button.ghost() };
        button.on_click(cx.listener(move |this, _, window, cx| this.change(window, cx, |this| work(&mut this.looks))))
    }

    fn save(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (glb, to) = (self.glb.clone(), cx.prompt_for_new_path(std::path::Path::new(""), Some("model.glb")));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(to))) = to.await else { return };
            let result = cx.background_executor().spawn(async move { std::fs::write(to, &*glb) }).await;
            let _ = this.update(cx, |this, cx| {
                this.error = result.err().map(|why| format!("The model could not be saved: {why}").into());
                cx.notify();
            });
        })
        .detach();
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
            .children(self.error.clone().map(|e| ui::message(e, cx)))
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
                this.change(window, cx, |this| if button == MouseButton::Left && !e.modifiers.shift { this.camera.orbit(x, y) } else { this.camera.pan(x / height, y / height) });
            }))
            .on_scroll(cx.listener(|this, e: &ScrollEvent, window, cx| {
                let steps = f32::from(e.delta.pixel_delta(px(20.)).y) / 20.0;
                this.change(window, cx, |this| this.camera.zoom(steps));
            }));
        let looks = self.looks;
        v_flex()
            .size_full()
            .child(
                ui::bar(cx)
                    .child(self.switch("textures", "Textures", looks.textures, cx, |l| l.textures = !l.textures))
                    .child(self.switch("wireframe", "Wireframe", looks.wireframe, cx, |l| l.wireframe = !l.wireframe))
                    .child(self.switch("grid", "Grid", looks.grid, cx, |l| l.grid = !l.grid))
                    .child(Button::new("fit").small().ghost().label("Reset view").on_click(cx.listener(|this, _, window, cx| this.change(window, cx, |this| this.camera = this.start))))
                    .child(div().flex_1())
                    .child(Button::new("glb").small().ghost().label("Save as .glb").tooltip("A 3D model that Blender and most other programs can open").on_click(cx.listener(|this, _, window, cx| this.save(window, cx)))),
            )
            .child(picture)
            .child(
                h_flex()
                    .flex_none()
                    .w_full()
                    .px_3()
                    .py_1()
                    .gap_4()
                    .justify_between()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(if self.note.is_empty() { self.facts.clone() } else { format!("{}  ·  {}", self.facts, self.note).into() })
                    .child("Drag to turn, right drag to move, scroll to zoom"),
            )
    }
}
