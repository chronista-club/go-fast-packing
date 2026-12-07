//! Mac の窓に、GPU の描画面を WebView の下へ差し込み、専用の thread で描く（design 42）。
//!
//! WebView は透明にしてあり、画面側が表示域の所だけ何も塗らずに穴にする。その穴からこの面が見える。
//! 図の指示が無い間は何も描かない（静止中の負荷を持たない）。

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::mpsc;

use cad_render::gpu::{Renderer, Uploaded};
use cad_render::surface::SurfaceTarget;
use cad_render::text::Font;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView, NSWindow, NSWindowOrderingMode};
use objc2_quartz_core::CAMetalLayer;

use super::{Show, frame, scenes};

/// GPU に送り済みの図を、いくつまで持っておくか。
const UPLOADED: usize = 8;

enum Message {
    Show(Show),
    Hide,
    Resize(u32, u32),
}

/// 差し込んだ描画面。落とすと、描画の thread は次の指示を待つ所で終わる（終わるのを待ちはしない）。
pub struct Host {
    tx: mpsc::Sender<Message>,
    // view は窓の階層が、layer は view と GPU の面（wgpu が retain する）が持つ。倍率を変えるために、ここでも持っておく。
    _view: Retained<NSView>,
    layer: Retained<CAMetalLayer>,
}

impl Host {
    /// wry が作った親 view の中で、WebView の下に描画面を差し込む。GPU を使えなければ理由を返す。
    ///
    /// # Safety
    /// `ns_window` は main thread で使える NSWindow。WebView を作った後に、main thread から呼ぶ。
    pub unsafe fn attach(ns_window: *mut c_void, width: u32, height: u32) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or("main thread ではない")?;
        // SAFETY: 呼び出し側が、有効な NSWindow であることを約束している。
        let window: &NSWindow = unsafe { &*(ns_window as *const NSWindow) };
        let parent = window.contentView().ok_or("窓に contentView が無い")?;
        let subviews = parent.subviews();
        let web = subviews.firstObject().ok_or("WebView が親 view に無い")?;

        let view = NSView::initWithFrame(NSView::alloc(mtm), parent.bounds());
        let layer = CAMetalLayer::new();
        layer.setContentsScale(window.backingScaleFactor());
        // 先に layer を渡してから wantsLayer を立てる（layer-hosting view）。
        view.setLayer(Some(&layer));
        view.setWantsLayer(true);
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );

        let layer_ptr = Retained::as_ptr(&layer) as *mut c_void;
        // SAFETY: layer は有効で、面より長く生きる。wgpu は面を作るときに layer を retain し、面を落とすまで持ち続ける。
        // この関数の中では、`layer` 自身も持っている。
        let (target, renderer) =
            unsafe { SurfaceTarget::from_core_animation_layer(layer_ptr, width, height) }
                .ok_or("GPU の描画面を作れない")?;
        // GPU の準備と描画の thread の両方ができてから、窓に差し込む（失敗したときに空の view を残さない）。
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("plan-gpu".into())
            .spawn(move || run(target, renderer, rx))
            .map_err(|e| format!("描画の thread を起こせない: {e}"))?;
        parent.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, Some(&web));
        Ok(Self {
            tx,
            _view: view,
            layer,
        })
    }

    /// 窓の表示の倍率が変わった（倍率の違うディスプレイへ移した）。main thread から呼ぶ。
    pub fn set_scale(&self, scale: f64) {
        if scale.is_finite() && scale > 0.0 {
            self.layer.setContentsScale(scale);
        }
    }

    pub fn show(&self, show: Show) {
        let _ = self.tx.send(Message::Show(show));
    }

    pub fn hide(&self) {
        let _ = self.tx.send(Message::Hide);
    }

    /// 窓の大きさ（物理 px）が変わった。
    pub fn resize(&self, width: u32, height: u32) {
        let _ = self.tx.send(Message::Resize(width, height));
    }
}

/// 描画の thread。指示が届いたときだけ描く。溜まった指示はまとめて反映し、描くのは 1 回にする。
fn run(mut target: SurfaceTarget, mut renderer: Renderer, rx: mpsc::Receiver<Message>) {
    // OS のフォントの一覧を読むので時間がかかる。main thread を待たせないよう、ここで探す。
    match Font::system() {
        Some(font) => {
            tracing::info!(target: "plan_gpu", "文字のフォント: {}", font.family);
            renderer.set_font(font);
        }
        None => tracing::warn!(target: "plan_gpu", "文字のフォントが見つからない。文字を描かない"),
    }
    let mut uploaded: HashMap<String, Uploaded> = HashMap::new();
    let mut order: VecDeque<String> = VecDeque::new();
    let mut current: Option<Show> = None;
    // 置き場に無かった鍵。同じ鍵で記録を繰り返さない（ドラッグのたびに指示が届く）。
    let mut missing: Option<String> = None;
    while let Ok(first) = rx.recv() {
        for message in std::iter::once(first).chain(rx.try_iter()) {
            match message {
                Message::Show(show) => current = Some(show),
                Message::Hide => current = None,
                Message::Resize(w, h) => target.resize(w, h),
            }
        }
        let Some(show) = &current else {
            // 表示域が閉じている間は、WebView が全面を覆っている。描く必要が無い。
            continue;
        };
        let background = show.background.map(|c| f64::from(c) / 255.0);
        if !uploaded.contains_key(&show.key) {
            let Some(geometry) = scenes().get(&show.key) else {
                if missing.as_deref() != Some(show.key.as_str()) {
                    tracing::warn!(target: "plan_gpu", "図が置き場に無い: {}", show.key);
                    missing = Some(show.key.clone());
                }
                // 前に描いた別の図を残さない。背景の色だけにする。
                target.frame(background, |_| {});
                continue;
            };
            uploaded.insert(show.key.clone(), renderer.upload(&geometry));
            order.push_back(show.key.clone());
            while order.len() > UPLOADED {
                if let Some(old) = order.pop_front() {
                    uploaded.remove(&old);
                }
            }
        }
        // 置き場から捨てられないよう、描くたびに「使った」ことにする。
        let _ = scenes().get(&show.key);
        let plan = frame(show, target.size());
        let drawing = &uploaded[&show.key];
        target.frame(background, |pass| {
            if let Some(plan) = plan {
                renderer.draw(pass, drawing, plan.camera, plan.viewport);
            }
        });
    }
}
