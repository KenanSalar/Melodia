//! The device Settings ▸ Effects and the equalizer's dialog speak for, and the settings each
//! device keeps painted for it.
//!
//! They speak for the device the engine plays through, read back from the engine on each output
//! change and as a stand-in for it starts or ends, rather than from the Output card, which may not
//! have listed a device this run. Every write names that device as they last showed it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use async_compat::Compat;
use slint::ComponentHandle;

use crate::ui::signal::on_signal;
use crate::ui::undo::UndoWindow;
use crate::ui::{correction, crossfeed, equalizer, parametric_import};
use tunebirch_app::library;
use tunebirch_app::library::heard_device::{DeviceTarget, Heard};
use tunebirch_app::state::AppState;
use tunebirch_core::error::describe;
use tunebirch_ui::{AppWindow, HeardDevice, HeardDeviceUi};

/// Wires every per-device setting and keeps them on the device heard. UI thread.
pub fn install(ui: &AppWindow, state: &AppState, undo: &Rc<UndoWindow>) {
    let settings = Rc::new(DeviceSettings {
        state: state.clone(),
        ui: ui.as_weak(),
        heard: RefCell::new(None),
        asked: Cell::new(0),
        landed: Cell::new(0),
    });
    let s = Rc::clone(&settings);
    ui.global::<HeardDeviceUi>().on_refresh(move || s.refresh_unless_running());

    correction::install(ui, undo, &settings);
    crossfeed::install(ui, &settings);
    equalizer::install(ui, undo, &settings);
    parametric_import::install(ui, undo, &settings);

    for signal in [&state.output_changed, &state.stand_in_changed] {
        let s = Rc::clone(&settings);
        let followed = on_signal(signal, ui.as_weak(), "device settings", move |_| s.refresh());
        if let Err(e) = followed {
            log::warn!("The device settings won't follow the output: {}", describe(&e));
        }
    }
}

pub(crate) struct DeviceSettings {
    state: AppState,
    ui: slint::Weak<AppWindow>,
    /// `None` until the first naming lands.
    heard: RefCell<Option<Heard>>,
    /// Moved by each naming, so one landing late can't repaint over a newer.
    asked: Cell<u64>,
    /// The newest naming that came back, so a surface mounting joins one still running rather
    /// than listing every device again.
    landed: Cell<u64>,
}

impl DeviceSettings {
    pub(crate) fn state(&self) -> &AppState {
        &self.state
    }

    /// A naming already running paints every surface when it lands, the one mounting included.
    fn refresh_unless_running(self: &Rc<Self>) {
        if self.landed.get() == self.asked.get() {
            self.refresh();
        }
    }

    /// Names the device heard off the UI thread, the listing that names it being blocking.
    fn refresh(self: &Rc<Self>) {
        let asked = self.asked.get().wrapping_add(1);
        self.asked.set(asked);
        let state = self.state.clone();
        let naming =
            self.state.runtime.spawn_blocking(move || library::heard_device::heard(&state));
        let settings = Rc::downgrade(self);
        let spawned = slint::spawn_local(Compat::new(async move {
            let named = naming.await;
            if let Err(e) = &named {
                log::warn!("device settings: naming the device failed: {}", describe(e));
            }
            let Some(settings) = settings.upgrade() else { return };
            if settings.asked.get() != asked {
                return;
            }
            // A failed naming lands too, or every later mount would wait on it.
            settings.landed.set(asked);
            if let Ok(heard) = named {
                *settings.heard.borrow_mut() = Some(heard);
                settings.paint();
            }
        }));
        if let Err(e) = spawned {
            log::warn!("device settings: naming not spawned: {}", describe(&e));
            self.landed.set(asked);
        }
    }

    /// The device a write lands on, `None` until one has been named.
    pub(crate) fn target(&self) -> Option<DeviceTarget> {
        self.heard.borrow().as_ref().map(|heard| heard.target.clone())
    }

    /// The device as last named, and what each setting holds for it now.
    pub(crate) fn paint(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let g = ui.global::<HeardDeviceUi>();
        let heard = self.heard.borrow();
        let Some(heard) = heard.as_ref() else {
            g.set_device(HeardDevice::Pending);
            return;
        };
        g.set_device(heard_device(heard));
        g.set_device_name(heard.target.device_name.clone().unwrap_or_default().into());
        let device = heard.target.device.as_deref();
        correction::paint(&ui, &self.state, device);
        crossfeed::paint(&ui, &self.state, device);
        equalizer::paint(&ui, &self.state, device);
    }
}

fn heard_device(heard: &Heard) -> HeardDevice {
    match (&heard.target.device, heard.connected) {
        (None, _) => HeardDevice::SystemDefault,
        (Some(_), true) => HeardDevice::Connected,
        (Some(_), false) => HeardDevice::NotConnected,
    }
}
