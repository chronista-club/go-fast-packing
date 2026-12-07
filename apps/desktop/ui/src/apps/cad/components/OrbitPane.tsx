import { createEffect, createMemo, createSignal, For, onCleanup, onSettled, Show } from "solid-js";
import { AmbientLight, Box3, Color, DirectionalLight, OrthographicCamera, Scene, Sphere, WebGLRenderer } from "three";
import { OrbitControls } from "three/addons/controls/OrbitControls.js";
import {
  disposeOrbitModel, fitOrbitCamera, highlightOrbit, makeOrbitModel, parseOrbitScene, pickOrbit, readOrbitScene, sameOrbitScene, sceneUpTo,
  type OrbitFrom, type OrbitScene, type OrbitTarget,
} from "../orbit";
import { svgDataUrl } from "../plan";

/** 押してから離すまでの動きがこの px 以内ならクリック（部材を選ぶ）。超えたらドラッグ（回転・移動）で、選ばない。 */
const CLICK_SLOP = 4;

/**
 * 立体を描いて操作する。外れるとき（タブ・STEP の切り替え、別の案件・別の文書の立体へ移るとき）に GPU と入力イベントを解放する。
 * 同じ文書の形が変わっても（文書が直された・表示する階を変えた）作り直さず、視点はそのままで形だけ差し替える。選択の変化でも作り直さない。
 */
function OrbitCanvas(props: { scene: OrbitScene; from: OrbitFrom; onUnavailable: () => void; selection: OrbitTarget | null; onSelect?: (target: OrbitTarget | null) => void }) {
  let host!: HTMLDivElement;
  let reset = () => {};
  onSettled(() => {
    const release: (() => void)[] = [];
    let stopped = false;
    let frame = 0;
    onCleanup(() => {
      stopped = true;
      cancelAnimationFrame(frame);
      release.reverse().forEach((dispose) => dispose());
    });
    try {
      const renderer = new WebGLRenderer({ antialias: true, alpha: false });
      release.push(() => { renderer.dispose(); renderer.forceContextLoss(); renderer.domElement.remove(); });
      renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
      renderer.domElement.setAttribute("aria-label", `建物の3D。ドラッグで回転、ホイールで拡大縮小、右ドラッグで移動${props.onSelect ? "、クリックで部材を選ぶ" : ""}`);
      host.append(renderer.domElement);
      const scene = new Scene();
      scene.background = new Color(0xf7f5f0);
      let model = makeOrbitModel(props.scene);
      release.push(() => disposeOrbitModel(model));
      scene.add(model, new AmbientLight(0xffffff, 0.8));
      const light = new DirectionalLight(0xffffff, 1.3);
      light.position.set(8, 12, 6);
      scene.add(light);
      // 画面に収める基準（形の範囲と半径）。視点を戻したときだけ今の形に合わせ直す。形が変わっても、見ている大きさを勝手に変えない。
      let bounds = new Box3().setFromObject(model);
      const fitRadius = () => Math.max(bounds.getBoundingSphere(new Sphere()).radius, 0.1);
      let radius = fitRadius();
      const camera = new OrthographicCamera();
      const controls = new OrbitControls(camera, renderer.domElement);
      release.push(() => controls.dispose());
      controls.minZoom = 0.25;
      controls.maxZoom = 16;
      // 動いていない間は描かない。慣性や自動回転は使わない。
      const draw = () => {
        if (stopped || frame) return;
        frame = requestAnimationFrame(() => {
          frame = 0;
          if (stopped) return;
          try { renderer.render(scene, camera); } catch { props.onUnavailable(); }
        });
      };
      const aspect = () => Math.max(host.clientWidth, 1) / Math.max(host.clientHeight, 1);
      reset = () => {
        radius = fitRadius();
        controls.target.copy(fitOrbitCamera(camera, bounds, aspect(), props.from));
        controls.update();
        draw();
      };
      controls.addEventListener("change", draw);
      release.push(() => controls.removeEventListener("change", draw));
      // 部材を選ぶ（単位 3b）: 動かさずに離した左クリックだけ。今のカメラで手前に見えている面の部材を返し、何も無い所は選択を外す。
      const canvas = renderer.domElement;
      let press: { x: number; y: number } | null = null;
      const pressed = (event: PointerEvent) => { press = event.isPrimary && event.button === 0 ? { x: event.clientX, y: event.clientY } : null; };
      const released = (event: PointerEvent) => {
        const start = press;
        press = null;
        if (!start || !props.onSelect || Math.hypot(event.clientX - start.x, event.clientY - start.y) > CLICK_SLOP) return;
        const rect = canvas.getBoundingClientRect();
        if (rect.width <= 0 || rect.height <= 0) return;
        props.onSelect(pickOrbit(model, camera, ((event.clientX - rect.left) / rect.width) * 2 - 1, 1 - ((event.clientY - rect.top) / rect.height) * 2));
      };
      const cancelled = () => { press = null; };
      canvas.addEventListener("pointerdown", pressed);
      canvas.addEventListener("pointerup", released);
      canvas.addEventListener("pointercancel", cancelled);
      release.push(() => { canvas.removeEventListener("pointerdown", pressed); canvas.removeEventListener("pointerup", released); canvas.removeEventListener("pointercancel", cancelled); });
      // 形が変わったら、視点（向き・拡大・見ている位置）はそのままで形だけ差し替える。直した結果を、見ていた所でそのまま確かめられる。
      createEffect(() => props.scene, (next, prev) => {
        if (prev === undefined || !next) return; // 形が無くなるときは親がこの部品ごと外す
        scene.remove(model);
        disposeOrbitModel(model);
        model = makeOrbitModel(next);
        scene.add(model);
        bounds = new Box3().setFromObject(model);
        highlightOrbit(model, props.selection);
        draw();
      });
      // 選んでいる部材を色で示す。平面で選んだものも、ここで選んだものも同じ。
      createEffect(() => props.selection, (sel) => { highlightOrbit(model, sel); draw(); });
      const contextLost = (event: Event) => { event.preventDefault(); if (!stopped) props.onUnavailable(); };
      renderer.domElement.addEventListener("webglcontextlost", contextLost);
      release.push(() => renderer.domElement.removeEventListener("webglcontextlost", contextLost));
      const resize = () => {
        const ratio = aspect();
        const halfHeight = radius * 1.12 / Math.min(ratio, 1);
        camera.left = -halfHeight * ratio;
        camera.right = halfHeight * ratio;
        camera.top = halfHeight;
        camera.bottom = -halfHeight;
        camera.updateProjectionMatrix();
        renderer.setSize(Math.max(host.clientWidth, 1), Math.max(host.clientHeight, 1));
        draw();
      };
      const observer = new ResizeObserver(resize);
      release.push(() => observer.disconnect());
      observer.observe(host);
      reset();
      resize();
    } catch {
      props.onUnavailable();
    }
  });
  return <>
    <div class="plan-orbit-tools">
      <span>ドラッグで回転 · ホイールで拡大縮小 · 右ドラッグで移動<Show when={props.onSelect}> · クリックで部材を選ぶ</Show></span>
      <button class="drawing-nav-btn" onClick={() => reset()}>視点を戻す</button>
    </div>
    <div class="plan-orbit-viewport" ref={host} />
  </>;
}

type Props = {
  /** どの案件・どの文書の立体か。変わったら作り直す（別の建物に、前の視点・表示する階・静止画の切替を持ち越さない） */
  identity?: string;
  /** 保存済みの 3D の図（`<stem>-3D.svg`）。静止画と、文書の形が届かないときの互換表示に使う。まだ描いていなければ空 */
  svg: string;
  /** 文書から直接作った今の形（design 39 単位 3b）。あればこちらを描く */
  live?: OrbitScene | null;
  /** 保存済みの図が図面文書より古い（静止画に切り替えたときだけ注意を出す。操作中の形は文書のもの） */
  stale?: boolean;
  onRegenerate: () => void;
  selection?: OrbitTarget | null;
  onSelect?: (target: OrbitTarget | null) => void;
};

export default function OrbitPane(props: Props) {
  // 同じ内容の gfp:plan 通知ではカメラをリセットしない。
  const source = createMemo(() => props.svg);
  const saved = createMemo(() => (source() ? readOrbitScene(source()) : null));
  // 文書から届いた形を優先する。native は毎 turn 同じ内容を新しい値で配るので、内容が同じなら前の形を保つ（差し替えない）。
  const data = createMemo<OrbitScene | null>((previous: OrbitScene | null = null) => {
    const next = (props.live ? parseOrbitScene(props.live) : null) ?? saved();
    return previous && next && sameOrbitScene(previous, next) ? previous : next;
  });
  // 最初の向きと積む階は、Agent が最後に描いた図（保存済みの図）の指定があればそれに揃える。無ければ文書の形の既定（南東・一番上の階まで）。
  const from = (): OrbitFrom => saved()?.from ?? data()?.from ?? "se";
  const floors = () => data()?.floors ?? [];
  const [wanted, setWanted] = createSignal<string | null>(null);
  const top = () => {
    const scene = data();
    if (!scene) return "";
    const known = (name: string | null | undefined): name is string => !!name && floors().some((floor) => floor.name === name);
    return known(wanted()) ? wanted()! : known(saved()?.top) ? saved()!.top : scene.top;
  };
  const shown = createMemo(() => { const scene = data(); return scene ? sceneUpTo(scene, top()) : null; });
  const [unavailable, setUnavailable] = createSignal(false);
  const [still, setStill] = createSignal(false);
  createEffect(data, () => { setUnavailable(false); });
  // 視点を保つのは同じ文書の形が変わったときだけ。別の案件・別の文書へ移ったら、表示する階と静止画の切替を戻し、下で立体ごと作り直す。
  const identity = createMemo(() => props.identity ?? "");
  createEffect(identity, (_, prev) => { if (prev !== undefined) { setWanted(null); setStill(false); } });
  // 静止画に切り替えられるのは、保存済みの図があるときだけ。
  const interactive = () => shown() !== null && !unavailable() && !(still() && !!source());
  return <div class="plan-orbit">
    <div class="plan-orbit-heading">
      <span>{data() ? data()!.building : "建物の立体"}
        <Show when={data()}>
          {/* 上の階があると下の階の中が見えない。表示する階を選ぶ（階が 1 つなら選択肢を出さない） */}
          <Show when={interactive() && floors().length > 1} fallback={<> — {top()} まで</>}>
            <select class="plan-orbit-floor" aria-label="表示する階" value={top()} onChange={(event) => setWanted(event.currentTarget.value)}>
              <For each={floors()}>{(floor) => <option value={floor.name}>{floor.name} まで</option>}</For>
            </select>
          </Show>
        </Show>
      </span>
      <Show when={data() && !unavailable() && source()}>
        <button class="drawing-nav-btn" onClick={() => setStill((value) => !value)}>{still() ? "3Dで操作" : "静止画"}</button>
      </Show>
    </div>
    <Show when={interactive()} fallback={<>
      <Show when={!data()}>
        <div class="plan-orbit-note" role="status">この3D図は静止画です。描き直すとマウスで操作できます。
          <button class="drawing-nav-btn" onClick={props.onRegenerate}>描き直しをチャットで頼む</button>
        </div>
      </Show>
      <Show when={unavailable()}><p class="plan-orbit-note" role="status">{source() ? "この環境では3D操作を使えないため、静止画を表示しています。" : "この環境では3D操作を使えません。"}</p></Show>
      {/* 操作中の形は文書のものだが、静止画は保存済みの図。文書より古ければそう示す */}
      <Show when={data() && props.stale && source()}>
        <div class="plan-orbit-note" role="status">この静止画は図面文書より古い形です（まだ描き直されていません）。
          <button class="drawing-nav-btn" onClick={props.onRegenerate}>描き直しをチャットで頼む</button>
        </div>
      </Show>
      <Show when={source()}><img class="planpane-img plan-orbit-still" alt="建物の立体（静止画）" src={svgDataUrl(source())} /></Show>
    </>}>
      <Show when={identity() || "3d"} keyed>{(_identity) =>
        <OrbitCanvas scene={shown()!} from={from()} onUnavailable={() => setUnavailable(true)} selection={props.selection ?? null} onSelect={props.onSelect} />
      }</Show>
    </Show>
  </div>;
}
