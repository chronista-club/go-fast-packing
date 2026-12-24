//! GFP 埋込み LPD8 Rack ホスト（`creo-ui-inspector` + LNX `GearBridge`）。
//!
//! `modeling-factory` Studio と同じ Chronista 標準構成：
//! - GFP 専用 `/link` ハブを `GFP_LINK_PORT` (32210) で起動し、`vp-daemon` (32000/32100) や
//!   `mf-studio` (32200) と衝突しない。
//! - 既定で `InspectRackVariant::Lpd8` とバンドル `decks/gfp-materials.kdl` を表示。
//! - 物理 LNX / AKAI LPD8 mk2 リースは **起動時 OFF（opt-in）**、終了時に `SharedGearShutdownSlot`
//!   経由で同期リリースするため他アプリとハードウェアを取り合わない。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use creo_ui_gpui::{CreoAppThemeExt, InspectRackColumns, InspectRackVariant, logical_px, to_rgba};
use creo_ui_inspector::{
    InspectorPane, InspectorPaneConfig,
    gear_bridge::{GearShutdownHandle, GearUiCommand, spawn_gear_bridge_with_cleanup},
    hub::{HubHandle, spawn_hybrid_hub},
};
use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription, Window,
    div,
};

use crate::editor_link::{GFP_DECK_KDL, GFP_DECK_STEM, GFP_LINK_PORT, GFP_SURFACE_ID};

pub const GEAR_SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(800);

pub type SharedGearShutdownSlot = Arc<Mutex<Option<GearShutdownHandle>>>;

#[must_use]
pub fn new_gear_shutdown_slot() -> SharedGearShutdownSlot {
    Arc::new(Mutex::new(None))
}

pub fn shutdown_gear_slot_blocking(slot: &SharedGearShutdownSlot) {
    let handle = slot.lock().ok().and_then(|mut g| g.take());
    if let Some(h) = handle {
        h.shutdown_blocking(GEAR_SHUTDOWN_TIMEOUT);
    }
}

pub struct GfpRackHost {
    pending_hub: Option<HubHandle>,
    pane: Option<Entity<InspectorPane>>,
    _pane_observation: Option<Subscription>,
    hardware_enabled: bool,
    gear_shutdown_slot: SharedGearShutdownSlot,
    #[cfg(target_os = "macos")]
    coremidi_main_anchor: Option<midir::MidiInput>,
}

impl GfpRackHost {
    pub fn new(gear_shutdown_slot: SharedGearShutdownSlot) -> Self {
        let hub = spawn_hybrid_hub(GFP_LINK_PORT);
        Self {
            pending_hub: Some(hub),
            pane: None,
            _pane_observation: None,
            hardware_enabled: false,
            gear_shutdown_slot,
            #[cfg(target_os = "macos")]
            coremidi_main_anchor: None,
        }
    }

    pub fn hardware_enabled(&self) -> bool {
        self.hardware_enabled
    }

    pub fn shutdown_hardware_blocking(&mut self, cx: &mut Context<Self>) {
        self.hardware_enabled = false;
        if let Some(pane) = self.pane.clone() {
            let _detached = pane.update(cx, |pane, cx| pane.detach_gear_bridge(cx));
        }
        shutdown_gear_slot_blocking(&self.gear_shutdown_slot);
    }

    pub fn set_hardware_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.hardware_enabled == enabled {
            return;
        }
        self.hardware_enabled = enabled;
        if !enabled {
            self.shutdown_hardware_blocking(cx);
            cx.notify();
            return;
        }
        if self.pane.is_some() {
            self.attach_hardware_now(cx);
        }
        cx.notify();
    }

    fn attach_hardware_now(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.pane.clone() else {
            return;
        };
        if self
            .gear_shutdown_slot
            .lock()
            .ok()
            .is_some_and(|g| g.is_some())
        {
            return;
        }

        // macOS メインスレッド（CFRunLoopGetMain）に CoreMIDI クライアントをアンカーしてから
        // LNX GearBridge を起動し、LNX 仮想 MIDI ポートのホットプラグを確実に拾う。
        #[cfg(target_os = "macos")]
        if self.coremidi_main_anchor.is_none() {
            self.coremidi_main_anchor = midir::MidiInput::new("gfp-gpui-coremidi").ok();
        }

        let gear = spawn_gear_bridge_with_cleanup(None);
        // 閉→開のトグル直後は LNX 側で lpd8 が Phase::Off になるため、明示的にリースを要求する
        let _ = gear.cmd_tx.send(GearUiCommand::SetGearEnabled {
            gear_id: "lpd8".into(),
            enabled: true,
        });
        if let Ok(mut guard) = self.gear_shutdown_slot.lock() {
            *guard = Some(gear.shutdown_handle());
        }
        pane.update(cx, |pane, cx| pane.attach_gear_bridge(gear, cx));
    }

    fn ensure_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pane.is_some() {
            return;
        }
        let Some(hub) = self.pending_hub.take() else {
            return;
        };
        let config = InspectorPaneConfig {
            initial_focus_surface: Some(GFP_SURFACE_ID.to_string()),
            default_review_lane: None,
            show_embedded_header: true,
            decks_dir: None,
        };
        let weak_self = cx.weak_entity();
        let pane = cx.new(|cx| {
            let mut pane = InspectorPane::new(hub, config, window, cx);
            pane.set_bundled_deck(GFP_DECK_STEM, GFP_DECK_KDL, None, cx);
            pane.set_inspect_rack_variant(InspectRackVariant::Lpd8, cx);
            pane.set_inspect_rack_columns(InspectRackColumns::Row1x8, cx);
            pane.set_inspect_rack_role_label("LPD8", cx);
            pane.set_show_inspect_rack(true, cx);
            pane.set_hardware_toggle_handler(move |enabled, _window, cx| {
                let _ = weak_self.update(cx, |host, cx| host.set_hardware_enabled(enabled, cx));
            });
            pane
        });
        self._pane_observation = Some(cx.observe(&pane, |_, _, cx| cx.notify()));
        self.pane = Some(pane);
        if self.hardware_enabled {
            self.attach_hardware_now(cx);
        }
    }
}

impl Drop for GfpRackHost {
    fn drop(&mut self) {
        shutdown_gear_slot_blocking(&self.gear_shutdown_slot);
    }
}

impl Render for GfpRackHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_pane(window, cx);
        match &self.pane {
            Some(pane) => div().size_full().child(pane.clone()),
            None => {
                let theme = cx.creo_theme_for_window(window);
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(logical_px(12.0))
                    .text_color(to_rgba(theme.text_secondary))
                    .child("LPD8 Rack を起動しています…")
            }
        }
    }
}
