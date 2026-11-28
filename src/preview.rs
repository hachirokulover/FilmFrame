use crate::geometry::{Point, Rotation};
use eframe::egui::{self, Color32, Pos2, Rect, Response, Sense, TextureHandle, Ui, Vec2};

pub const MAX_SIDE: u32 = 2400;
pub const MAX_ZOOM: f32 = 8.;

pub struct Navigation {
    pub zoom: f32,
    focus: Vec2,
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            zoom: 1.,
            focus: Vec2::splat(0.5),
        }
    }
}

impl Navigation {
    pub fn scale(&mut self, factor: f32) {
        self.zoom = (self.zoom * factor).clamp(1., MAX_ZOOM);
    }

    pub fn rotate(&mut self, direction: Rotation) {
        let point = direction.view_point(Point::new(self.focus.x, self.focus.y));
        self.focus = egui::vec2(point.x, point.y);
    }

    fn focus_for(&self, viewport: Rect, size: Vec2) -> Vec2 {
        let half = (viewport.size() * 0.5 / size).min(Vec2::splat(0.5));
        self.focus.max(half).min(Vec2::splat(1.) - half)
    }

    fn zoom_at(&mut self, pane: &Pane<'_>, pointer: Pos2, wheel: f32) {
        let previous_size = pane.fit_size() * self.zoom;
        let offset = pointer - pane.viewport.center();
        let anchor = self.focus_for(pane.viewport, previous_size) + offset / previous_size;
        self.scale((wheel / 220.).exp2());
        let size = pane.fit_size() * self.zoom;
        self.focus = anchor - offset / size;
        self.focus = self.focus_for(pane.viewport, size);
    }

    fn pan(&mut self, pane: &Pane<'_>, delta: Vec2) {
        let size = pane.fit_size() * self.zoom;
        self.focus = self.focus_for(pane.viewport, size) - delta / size;
        self.focus = self.focus_for(pane.viewport, size);
    }
}

pub struct Pane<'a> {
    pub viewport: Rect,
    pub texture: &'a TextureHandle,
    pub rotation: Rotation,
}

impl Pane<'_> {
    fn fit_size(&self) -> Vec2 {
        let [width, height] = self.rotation.size(self.texture.size());
        let size = egui::vec2(width as f32, height as f32);
        size * (self.viewport.width() / size.x).min(self.viewport.height() / size.y)
    }

    pub fn interact(&self, ui: &Ui, id: &'static str, eyedropper: bool, zoom: f32) -> Response {
        let sense = if eyedropper {
            Sense::click_and_drag()
        } else {
            Sense::drag()
        };
        let response = ui.interact(self.viewport, ui.id().with(id), sense);
        if response.dragged() {
            response.on_hover_cursor(egui::CursorIcon::Grabbing)
        } else if eyedropper {
            response.on_hover_cursor(egui::CursorIcon::Crosshair)
        } else if zoom > 1. {
            response.on_hover_cursor(egui::CursorIcon::Grab)
        } else {
            response
        }
    }

    pub fn navigate(&self, response: &Response, navigation: &mut Navigation) {
        let delta = response.drag_delta();
        if delta != Vec2::ZERO {
            navigation.pan(self, delta);
        }
        if response.contains_pointer()
            && let (wheel, Some(pointer)) = response
                .ctx
                .input(|input| (input.raw_scroll_delta.y, input.pointer.hover_pos()))
            && wheel != 0.
        {
            navigation.zoom_at(self, pointer, wheel);
            response.ctx.request_repaint();
        }
    }

    pub fn paint(&self, ui: &Ui, navigation: &Navigation) -> PlacedPhoto {
        let size = self.fit_size() * navigation.zoom;
        let focus = navigation.focus_for(self.viewport, size);
        let offset = (Vec2::splat(0.5) - focus) * size;
        let rect = Rect::from_center_size(self.viewport.center() + offset, size);
        let mut mesh = egui::Mesh::with_texture(self.texture.id());
        for (pos, point) in [
            (rect.left_top(), Point::new(0., 0.)),
            (rect.right_top(), Point::new(1., 0.)),
            (rect.right_bottom(), Point::new(1., 1.)),
            (rect.left_bottom(), Point::new(0., 1.)),
        ] {
            let uv = self.rotation.source_point(point);
            mesh.vertices.push(egui::epaint::Vertex {
                pos,
                uv: egui::pos2(uv.x, uv.y),
                color: Color32::WHITE,
            });
        }
        mesh.indices.extend([0, 1, 2, 0, 2, 3]);
        ui.painter()
            .with_clip_rect(self.viewport)
            .add(egui::Shape::mesh(mesh));
        PlacedPhoto {
            viewport: self.viewport,
            rect,
            rotation: self.rotation,
        }
    }
}

pub struct PlacedPhoto {
    pub viewport: Rect,
    pub rect: Rect,
    rotation: Rotation,
}

impl PlacedPhoto {
    pub fn to_screen(&self, source: Point) -> Pos2 {
        let point = self.rotation.view_point(source);
        self.rect.min + egui::vec2(point.x * self.rect.width(), point.y * self.rect.height())
    }

    pub fn to_source(&self, position: Pos2) -> Point {
        let uv = ((position - self.rect.min) / self.rect.size()).clamp(Vec2::ZERO, Vec2::splat(1.));
        self.rotation.source_point(Point::new(uv.x, uv.y))
    }
}
