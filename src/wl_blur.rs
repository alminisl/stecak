//! Wayland background blur via ext-background-effect-v1, which KWin 6.8 offers instead of the
//! older org_kde_kwin_blur that winit's `set_blur` speaks. Talks to winit's own connection.

use parking_lot::Mutex;
use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_compositor::WlCompositor, wl_region::WlRegion, wl_registry::WlRegistry, wl_surface::WlSurface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1 as Manager;
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1 as Effect;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use winit::window::Window;

struct State;
impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(State: WlCompositor);
delegate_noop!(State: WlRegion);
delegate_noop!(State: ignore Manager);
delegate_noop!(State: Effect);

struct Blur {
    conn: Connection,
    qh: QueueHandle<State>,
    compositor: WlCompositor,
    effect: Effect,
}

// One window per process, so one effect object; it must outlive the toggle calls.
static BLUR: Mutex<Option<Blur>> = Mutex::new(None);

fn init(window: &Window) -> Option<Blur> {
    let RawDisplayHandle::Wayland(d) = window.display_handle().ok()?.as_raw() else { return None };
    let RawWindowHandle::Wayland(w) = window.window_handle().ok()?.as_raw() else { return None };
    // SAFETY: both pointers belong to winit's live connection and our live window surface.
    let conn = Connection::from_backend(unsafe { Backend::from_foreign_display(d.display.as_ptr().cast()) });
    let surface = WlSurface::from_id(&conn, unsafe { ObjectId::from_ptr(WlSurface::interface(), w.surface.as_ptr().cast()) }.ok()?).ok()?;
    let (globals, queue) = registry_queue_init::<State>(&conn).ok()?;
    let qh = queue.handle();
    let manager: Manager = globals.bind(&qh, 1..=1, ()).ok()?;
    let compositor: WlCompositor = globals.bind(&qh, 1..=6, ()).ok()?;
    let effect = manager.get_background_effect(&surface, &qh, ());
    // The queue only carries the ignored capabilities event; leak it so the objects stay valid.
    std::mem::forget(queue);
    Some(Blur { conn, qh, compositor, effect })
}

/// Turn blur behind the whole window on or off. False when the compositor lacks the protocol.
/// Takes effect on the surface's next commit, i.e. the next frame we present.
pub fn set(window: &Window, on: bool) -> bool {
    let mut slot = BLUR.lock();
    if slot.is_none() {
        *slot = init(window);
    }
    let Some(b) = slot.as_ref() else { return false };
    if on {
        let region = b.compositor.create_region(&b.qh, ());
        region.add(0, 0, i32::MAX, i32::MAX);
        b.effect.set_blur_region(Some(&region));
        region.destroy();
    } else {
        b.effect.set_blur_region(None);
    }
    let _ = b.conn.flush();
    true
}
