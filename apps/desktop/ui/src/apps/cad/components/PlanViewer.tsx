/**
 * PlanViewer — 平面図を大きく開く表示域（docs/design/42-plan-gpu-viewer.md）。
 *
 * 図は native の GPU の描画面（WebView の下に敷いてある）が描く。ここは、作業場の中央を覆う枠と操作だけを持つ。
 * 開いている間は、中央の中身を隠して body を透明にする。下の描画面は、図の外側をページの背景色で塗るので、
 * 表示域の外の見た目は変わらない。ドラッグで移動、ホイールで拡大縮小。図の上で選ぶ操作は、まだ持たない。
 */
import { createEffect, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import { Portal } from "@solidjs/web";
import { CUButton } from "@chronista-club/creo-ui/controls";
import { closesOnEscape, fitCamera, hideCommand, panCamera, postPlanGpu, rebaseCamera, resolveColor, showCommand, zoomCamera, type DrawingOrigin, type ViewerCamera } from "../viewer";

type Props = {
  /** native の図の鍵。図面文書が変わると変わる（カメラは保つ） */
  sceneKey: string;
  /** 図の大きさ（mm） */
  size: readonly [number, number];
  /** 図の原点が、図面文書のどこに当たるか。図面文書が変わって原点が動いたら、同じ場所を見続けるようにカメラを直す */
  origin: DrawingOrigin;
  title: string;
  onClose: () => void;
};

type Slot = { x: number; y: number; width: number; height: number };

export default function PlanViewer(props: Props) {
  // 器の直下に入れる。器の grid で、中央の領域と同じ場所を占める（サイドバーやチャットパネルの開閉にそのまま追従する）。
  const shell = document.querySelector<HTMLElement>(".app-shell");
  let canvas: HTMLDivElement | undefined;
  let probe: HTMLSpanElement | undefined;
  const [slot, setSlot] = createSignal<Slot | null>(null);
  const [cam, setCam] = createSignal<ViewerCamera | null>(null);
  let lastSentKey = "";

  const measure = () => {
    if (!canvas) return;
    const r = canvas.getBoundingClientRect();
    setSlot(prev => (prev && prev.x === r.left && prev.y === r.top && prev.width === r.width && prev.height === r.height ? prev : { x: r.left, y: r.top, width: r.width, height: r.height }));
  };
  const usable = (s: Slot | null): s is Slot => !!s && s.width > 0 && s.height > 0;
  const fit = () => { const s = slot(); if (usable(s)) setCam(fitCamera(props.size, s)); };
  // 全体を収めた大きさの 1/4 までしか縮めない（図を見失わないように）。
  const minZoom = () => { const s = slot(); return usable(s) ? fitCamera(props.size, s).zoom / 4 : 0.001; };
  // 図の外側の色 = ページの背景色。body は透明にしてあるので、同じ色を持つ見えない要素から読む。
  // トークンの色は oklch で届くので、文字列からは読めない。1 画素に塗らせて sRGB に解く。
  const background = () => resolveColor(probe ? getComputedStyle(probe).backgroundColor : "");

  // 送り直しのきっかけ。テーマや表示の倍率のように、値そのものは送るときに読むもののために使う。
  const [nudge, setNudge] = createSignal(0);
  const resend = () => setNudge(n => n + 1);

  // 図・場所・カメラが変わったら native へ伝える。1 フレームに 1 回にまとめ、送るときの最新の値を使う。
  let queued = false;
  let frame = 0;
  const stateKey = (k: string, n: number, s: Slot | null, c: ViewerCamera | null) =>
    s && c ? `${k}|${n}|${s.x},${s.y},${s.width},${s.height}|${c.cx},${c.cy},${c.zoom}` : "";
  const send = () => {
    // 送る直前にも測る。大きさを変えずに場所だけが動くことがある（チャットパネルを左右に入れ替えたときなど）。
    // 予約の印を戻す前に測る。ここで場所が変わっても、同じ指示をもう 1 回は予約しない。
    const r = canvas?.getBoundingClientRect();
    const s = r ? { x: r.left, y: r.top, width: r.width, height: r.height } : slot();
    measure();
    queued = false;
    const c = cam();
    lastSentKey = stateKey(props.sceneKey, nudge(), s, c);
    if (usable(s) && c) postPlanGpu(showCommand(props.sceneKey, s, window.devicePixelRatio || 1, c, background()));
  };
  createEffect(
    () => [props.sceneKey, nudge(), slot(), cam()] as const,
    ([k, n, s, c]) => {
      if (!usable(s) || !c || queued || stateKey(k, n, s, c) === lastSentKey) return;
      queued = true;
      frame = requestAnimationFrame(send);
    },
  );
  // 大きさが分かったら、最初に全体を収める。
  createEffect(() => !cam() && usable(slot()), ok => { if (ok) fit(); });
  // 図面文書が変わって図の原点が動いたら、同じ場所を見続けるようにカメラを直す。
  let origin = props.origin;
  createEffect(
    () => props.origin,
    (next) => {
      const c = untrack(cam);
      if (c) setCam(rebaseCamera(c, origin, next));
      origin = next;
    },
  );

  let drag: { x: number; y: number } | null = null;
  const down = (e: PointerEvent) => { drag = { x: e.clientX, y: e.clientY }; canvas?.setPointerCapture?.(e.pointerId); };
  const move = (e: PointerEvent) => {
    const c = cam();
    if (!drag || !c) return;
    setCam(panCamera(c, e.clientX - drag.x, e.clientY - drag.y));
    drag = { x: e.clientX, y: e.clientY };
  };
  const up = () => { drag = null; };
  const wheel = (e: WheelEvent) => {
    e.preventDefault();
    const c = cam(), s = slot();
    if (!c || !usable(s)) return;
    setCam(zoomCamera(c, Math.exp(-e.deltaY * 0.002), { x: e.clientX - s.x - s.width / 2, y: e.clientY - s.y - s.height / 2 }, minZoom()));
  };
  const step = (factor: number) => { const c = cam(); if (c) setCam(zoomCamera(c, factor, { x: 0, y: 0 }, minZoom())); };

  onSettled(() => {
    document.body.classList.add("plan-viewer-open");
    if (shell) shell.dataset.planViewer = "open";
    const later = () => requestAnimationFrame(measure);
    const resized = typeof ResizeObserver !== "undefined" ? new ResizeObserver(later) : undefined;
    if (canvas) resized?.observe(canvas);
    // 器の属性（サイドバーの開閉、チャットパネルの左右）が変わると、表示域は大きさを変えずに動くことがある。
    // ページの属性（テーマ）が変わると、図の外側の色が変わる。どちらも、測り直して送り直す。
    const changed = typeof MutationObserver !== "undefined" ? new MutationObserver(() => { later(); resend(); }) : undefined;
    if (shell) changed?.observe(shell, { attributes: true });
    changed?.observe(document.documentElement, { attributes: true });
    // 表示の倍率が違うディスプレイへ窓を移したとき。問い合わせは「今の倍率か」なので、変わるたびに、新しい倍率で作り直す。
    let unwatchScale = () => {};
    const watchScale = () => {
      if (typeof matchMedia !== "function") return;
      const query = matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`);
      const rescaled = () => { unwatchScale(); watchScale(); resend(); };
      query.addEventListener?.("change", rescaled);
      unwatchScale = () => query.removeEventListener?.("change", rescaled);
    };
    watchScale();
    const key = (e: KeyboardEvent) => { if (closesOnEscape(e, document)) props.onClose(); };
    window.addEventListener("resize", measure);
    window.addEventListener("keydown", key);
    // ホイールでページを動かさない（preventDefault するので passive にしない）。
    canvas?.addEventListener("wheel", wheel, { passive: false });
    measure();
    onCleanup(() => {
      // 予約した送信を取り消す。閉じたあとに描く指示が届くと、native が描き続ける。
      cancelAnimationFrame(frame);
      resized?.disconnect();
      changed?.disconnect();
      unwatchScale();
      window.removeEventListener("resize", measure);
      window.removeEventListener("keydown", key);
      canvas?.removeEventListener("wheel", wheel);
      document.body.classList.remove("plan-viewer-open");
      if (shell) delete shell.dataset.planViewer;
      postPlanGpu(hideCommand());
    });
  });

  return (
    <Portal mount={shell ?? document.body}>
      <div class="planviewer-host">
        <section class="planviewer" aria-label="平面図を大きく見る">
          <div class="planviewer-bar">
            <span class="planviewer-title">{props.title}</span>
            <span class="planviewer-hint">ドラッグで移動、ホイールで拡大縮小</span>
            <CUButton variant="outline" size="s" onClick={fit}>全体</CUButton>
            <CUButton variant="outline" size="s" aria-label="縮小" onClick={() => step(1 / 1.25)}>−</CUButton>
            <CUButton variant="outline" size="s" aria-label="拡大" onClick={() => step(1.25)}>＋</CUButton>
            <CUButton variant="outline" size="s" onClick={() => props.onClose()}>閉じる</CUButton>
          </div>
          <div ref={el => (canvas = el)} class="planviewer-canvas" onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={up} />
          <span ref={el => (probe = el)} class="planviewer-probe" aria-hidden="true" />
        </section>
      </div>
    </Portal>
  );
}
