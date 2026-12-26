//! Блюр под окном через ext-background-effect-v1, общий стандарт Wayland. Рисует его композитор, мы только называем область.
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_compositor::WlCompositor, wl_region::WlRegion, wl_registry::WlRegistry, wl_surface::WlSurface};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::ext::background_effect::v1::client::{ext_background_effect_manager_v1 as manager, ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1};

struct State { can: bool }
pub struct Blur { conn: Connection, queue: EventQueue<State>, state: State, compositor: WlCompositor, manager: manager::ExtBackgroundEffectManagerV1, effect: ExtBackgroundEffectSurfaceV1, now: Option<(i32, i32, i32)> }

impl Blur {
    /// None, если это не Wayland или композитор протокола не знает.
    pub fn new(display: RawDisplayHandle, window: RawWindowHandle) -> Option<Blur> {
        let (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(w)) = (display, window) else { return None };
        // То же соединение, что у окна, но своя очередь событий
        let conn = Connection::from_backend(unsafe { Backend::from_foreign_display(d.display.as_ptr().cast()) });
        let surface = WlSurface::from_id(&conn, unsafe { ObjectId::from_ptr(WlSurface::interface(), w.surface.as_ptr().cast()) }.ok()?).ok()?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn).ok()?;
        let q = queue.handle();
        let manager: manager::ExtBackgroundEffectManagerV1 = globals.bind(&q, 1..=1, ()).ok()?;
        let compositor = globals.bind(&q, 1..=4, ()).ok()?;
        let effect = manager.get_background_effect(&surface, &q, ());
        let mut state = State { can: false };
        queue.roundtrip(&mut state).ok()?;
        Some(Blur { conn, queue, state, compositor, manager, effect, now: None })
    }
    /// Размер и скругление в логических пикселях, None убирает блюр. Вступает в силу со следующим кадром.
    pub fn set(&mut self, to: Option<(i32, i32, i32)>) {
        let _ = self.queue.dispatch_pending(&mut self.state);
        let to = to.filter(|_| self.state.can);
        if to == self.now { return; }
        self.now = to;
        let Some((w, h, r)) = to else { self.effect.set_blur_region(None); let _ = self.conn.flush(); return };
        let region = self.compositor.create_region(&self.queue.handle(), ());
        for (x, y, w, h) in rows(w, h, r) { region.add(x, y, w, h); }
        self.effect.set_blur_region(Some(&region));
        region.destroy();
        let _ = self.conn.flush();
    }
}
impl Drop for Blur { fn drop(&mut self) { self.effect.destroy(); self.manager.destroy(); let _ = self.conn.flush(); } }

/// Окно из прямоугольников: сплошная середина и по строке на каждый пиксель скругления, чтобы блюр не торчал из углов.
fn rows(w: i32, h: i32, r: i32) -> Vec<(i32, i32, i32, i32)> {
    let r = r.min(w / 2).min(h / 2).max(0);
    let mut v = vec![(0, r, w, h - 2 * r)];
    for y in 0..r {
        let (r, d) = (r as f32, r as f32 - y as f32 - 0.5);
        let x = (r - (r * r - d * d).max(0.0).sqrt()).ceil() as i32;
        v.push((x, y, w - 2 * x, 1));
        v.push((x, h - 1 - y, w - 2 * x, 1));
    }
    v
}

impl Dispatch<manager::ExtBackgroundEffectManagerV1, ()> for State {
    fn event(s: &mut State, _: &manager::ExtBackgroundEffectManagerV1, e: manager::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {
        if let manager::Event::Capabilities { flags } = e { s.can = flags.into_result().is_ok_and(|f| f.contains(manager::Capability::Blur)); }
    }
}
impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut State, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<State>) {}
}
delegate_noop!(State: WlCompositor);
delegate_noop!(State: WlRegion);
delegate_noop!(State: ExtBackgroundEffectSurfaceV1);

#[cfg(test)]
mod tests {
    #[test] fn region_follows_corners() {
        assert_eq!(super::rows(100, 50, 0), [(0, 0, 100, 50)]);
        let v = super::rows(100, 50, 10);
        assert_eq!(v.iter().map(|r| r.3).sum::<i32>(), 50);
        assert!(v.iter().all(|r| r.0 >= 0 && r.0 * 2 + r.2 == 100 && r.0 <= 10));
        assert!(v[1].0 > v[19].0 && (v[1].1, v[2].1) == (0, 49));
    }
}
