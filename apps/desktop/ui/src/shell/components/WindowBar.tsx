import sidebarIcon from "@phosphor-icons/core/assets/regular/sidebar-simple.svg";

type WindowBarProps = {
  sidebarOpen: boolean;
  onToggleSidebar: () => void;
};

export default function WindowBar(props: WindowBarProps) {
  // native が設定した時だけ macOS の標準ボタン用の空間を確保する。
  const overlay = window.__GFP_TITLEBAR__ === true;
  const label = () => props.sidebarOpen ? "サイドバーを閉じる" : "サイドバーを開く";
  const startDrag = (event: MouseEvent) => {
    if (!overlay || event.button !== 0) return;
    event.preventDefault();
    window.ipc?.postMessage(JSON.stringify({ kind: "window", cmd: "drag" }));
  };
  return (
    <div class="window-bar" data-overlay={String(overlay)}>
      <button type="button" class="window-sidebar-toggle" title={`${label()} (⌘⇧[)`} aria-label={label()} aria-keyshortcuts="Meta+Shift+["
        aria-controls="app-sidebar" aria-expanded={props.sidebarOpen ? "true" : "false"} onClick={props.onToggleSidebar}>
        {/* ビルド時に取り込んだ Phosphor 公式 SVG のみ。外部入力は渡さない。 */}
        <span class="phosphor-icon" aria-hidden="true" innerHTML={sidebarIcon} />
      </button>
      <div class="window-drag-region" onMouseDown={startDrag} />
    </div>
  );
}
