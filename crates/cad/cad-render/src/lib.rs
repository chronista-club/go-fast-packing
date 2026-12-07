//! 平面図の表示リストを wgpu で描く（spec/design 41）。
//!
//! - `scene`: 解決済みの描画項目から、GPU に渡す素片（塗りの三角形・線分・文字）を作る。純関数で、GPU を使わない。
//! - `camera`: 図面 mm と画面 px の対応。
//! - `adapter`: `cad_plan` の表示リストを `scene` の入力に写す。`cad_plan` を知るのはここだけ。

//! - `text`: フォントを読み、文字の輪郭を三角形に割る。
//! - `gpu`: wgpu で描く。render pass の中に描くだけで、描画先は選ばない。
//! - `surface`: 窓の面に描くための準備と、1 フレームの段取り。面そのものは呼び出し側が用意する。

pub mod adapter;
pub mod camera;
pub mod gpu;
pub mod scene;
pub mod surface;
pub mod text;

/// 窓の面を用意する側が、同じ版の wgpu を使えるようにする。
pub use wgpu;
