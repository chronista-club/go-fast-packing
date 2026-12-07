// design 42: 平面図を大きく開く表示域。カメラの計算と、native へ渡す指示の形（純関数）。
import { expect, test } from "bun:test";
import { drawingOrigin, fitCamera, paintColor, panCamera, parseColor, rebaseCamera, resolveColor, showCommand, viewerSceneKey, zoomCamera, ZOOM_MAX } from "./viewer";
import { viewForStep } from "./workspace";
import type { PlanView } from "./plan";
import type { FloorGeometry } from "./select";

const geometry = (w = 12000, h = 8000): FloorGeometry => ({ view_box: [0, 0, w, h], points: [], grid: { x: [], y: [] }, walls: [], openings: [], rooms: [] });

test("全体を収めるカメラは、図の中心を表示域の中心に置き、余白を残して縦横の小さいほうに合わせる", () => {
  // 横長の表示域に、同じ比率の図。幅で決まる。
  const cam = fitCamera([12000, 8000], { width: 600, height: 400 });
  expect(cam.cx).toBe(6000);
  expect(cam.cy).toBe(4000);
  expect(cam.zoom).toBeCloseTo((600 / 12000) * 0.94, 9);
  // 縦に余る表示域でも、はみ出さない。
  const tall = fitCamera([12000, 8000], { width: 300, height: 900 });
  expect(tall.zoom).toBeCloseTo((300 / 12000) * 0.94, 9);
  // 大きさがまだ無い表示域では、数にならない値を出さない。
  expect(fitCamera([12000, 8000], { width: 0, height: 0 }).zoom).toBeGreaterThan(0);
});

test("ドラッグで、図は指の動いた分だけ動く", () => {
  const cam = { cx: 6000, cy: 4000, zoom: 0.05 };
  // 右へ 10 px・下へ 5 px 引くと、中心に来る点は左上へ移る。
  expect(panCamera(cam, 10, 5)).toEqual({ cx: 5800, cy: 3900, zoom: 0.05 });
});

test("拡大縮小は、指している点を動かさない", () => {
  const cam = { cx: 6000, cy: 4000, zoom: 0.05 };
  // 表示域の中心から右へ 100 px・下へ 50 px の点（図の 8000, 5000）を指して 2 倍にする。
  const next = zoomCamera(cam, 2, { x: 100, y: 50 }, 0.001);
  expect(next.zoom).toBeCloseTo(0.1, 9);
  expect(next.cx + 100 / next.zoom).toBeCloseTo(8000, 6);
  expect(next.cy + 50 / next.zoom).toBeCloseTo(5000, 6);
  // 上限と下限で止まる。止まったときも、指している点は動かない。
  const far = zoomCamera(cam, 1e9, { x: 100, y: 50 }, 0.001);
  expect(far.zoom).toBe(ZOOM_MAX);
  expect(far.cx + 100 / far.zoom).toBeCloseTo(8000, 6);
  expect(zoomCamera(cam, 1e-9, { x: 0, y: 0 }, 0.02).zoom).toBe(0.02);
  // 数にならない倍率では動かさない。
  expect(zoomCamera(cam, NaN, { x: 0, y: 0 }, 0.001)).toEqual(cam);
});

test("native へは、鍵・表示域・カメラ・背景の色を渡す", () => {
  const command = showCommand("abc", { x: 240, y: 76, width: 600, height: 400 }, 2, { cx: 6000, cy: 4000, zoom: 0.05 }, [10, 20, 30]);
  expect(command).toEqual({ kind: "plan_gpu", cmd: { op: "show", key: "abc", rect: [240, 76, 600, 400], dpr: 2, center: [6000, 4000], zoom: 0.05, background: [10, 20, 30] } });
});

test("背景の色は rgb の表記から読む。読めない表記は、画面に色を解かせる", () => {
  expect(parseColor("rgb(246, 247, 249)")).toEqual([246, 247, 249]);
  expect(parseColor("rgba(12, 13, 14, 1)")).toEqual([12, 13, 14]);
  expect(parseColor("color(srgb 0.5 0.25 1)")).toEqual([128, 64, 255]);
  // デザイントークンの色は oklch で届く（実アプリで確認）。文字列からは読まない。
  expect(parseColor("oklch(0.16 0.02 80)")).toBeNull();
  expect(parseColor("")).toBeNull();
  // 透明は色として読まない（色が決まっていない要素の既定値を、黒にしない）。
  expect(parseColor("rgba(0, 0, 0, 0)")).toBeNull();
  expect(parseColor("transparent")).toBeNull();
  expect(resolveColor("rgba(0, 0, 0, 0)", () => null)).toEqual([255, 255, 255]);
  // 読めない表記は、渡された「画面に解かせる手段」に任せる。それも無理なら白。
  expect(resolveColor("oklch(0.16 0.02 80)", () => [20, 18, 12])).toEqual([20, 18, 12]);
  expect(resolveColor("rgb(1, 2, 3)", () => [9, 9, 9])).toEqual([1, 2, 3]);
  expect(resolveColor("oklch(0.16 0.02 80)", () => null)).toEqual([255, 255, 255]);
});

test("平面の STEP の図に、GPU で描ける階だけ鍵を渡す", () => {
  const saved = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 12000 8000'></svg>";
  const withImage = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 12000 8000'><image href='data:image/png;base64,AAAA'/></svg>";
  const view: PlanView = { documents: [{ path: "GFP/plan.gfp", mtime_ms: 5, sheets: [
    { floor: "1F", path: "GFP/plan-1F.svg", mtime_ms: 5, svg: saved, geometry: geometry() },
    { floor: "3F", path: "GFP/plan-3F.svg", mtime_ms: 5, svg: withImage, geometry: geometry() },
    { floor: "4F", path: "GFP/plan-4F.svg", mtime_ms: 5, svg: saved, geometry: geometry() },
  ], floors: [
    // 1F: Agent の図が今の文書と合っている。2F: 図が無く、文書から描いた図が届いている。
    { floor: "1F", geometry: geometry(), scene_key: "k1" },
    { floor: "2F", geometry: geometry(), svg: saved, scene_key: "k2" },
    // 3F: 保存済みの図に下図の画像が入っている。GPU の絵と同じにならないので鍵を渡さない。
    { floor: "3F", geometry: geometry(), scene_key: "k3" },
    // 4F: native が図を作れなかった階（鍵が届かない）。
    { floor: "4F", geometry: geometry() },
  ] }], error: null };
  const plan = viewForStep(view, "plan").documents[0].sheets;
  expect(plan.map(s => [s.floor, viewerSceneKey(s) ?? null])).toEqual([["1F", "k1"], ["2F", "k2"], ["3F", null], ["4F", null]]);
  // 下図の STEP は Agent の図（下図の画像入り）を見せる場所なので、鍵を渡さない。
  const underlay = viewForStep(view, "underlay").documents[0].sheets;
  expect(underlay.every(s => viewerSceneKey(s) === undefined)).toBe(true);
  // 幾何の無い図（今の文書と合っていない図）は開けない。
  expect(viewerSceneKey({ floor: "1F", path: "p", mtime_ms: 1, svg: saved, scene_key: "k" })).toBeUndefined();
});

test("拡大は 1 mm = 4 px まで、縮小は渡した下限まで", () => {
  // 上限は数値で確かめる（定数どうしを比べると、定数を変えても通ってしまう）。
  expect(ZOOM_MAX).toBe(4);
  const cam = { cx: 100, cy: 100, zoom: 1 };
  expect(zoomCamera(cam, 100, { x: 0, y: 0 }, 0.01).zoom).toBe(4);
  expect(zoomCamera(cam, 0.001, { x: 0, y: 0 }, 0.25).zoom).toBe(0.25);
  // 数でない倍率と、0 以下の倍率では動かさない。
  expect(zoomCamera(cam, Number.NaN, { x: 0, y: 0 }, 0.01)).toEqual(cam);
  expect(zoomCamera(cam, 0, { x: 0, y: 0 }, 0.01)).toEqual(cam);
});

test("図の原点が幾何に添えてあればそのまま使い、無ければ通り芯か名前付きの点から求める", () => {
  // cad-plan が返す origin（SVG の (0, 0) に当たる文書の mm）。点も通り芯も無い階でも原点が分かる。
  expect(drawingOrigin({ ...geometry(), origin: [-2600, 3600] })).toEqual([-2600, 3600]);
  // 図の座標は、x が「文書の x − 原点の x」、y が「原点の y − 文書の y」（y は下向き）。
  const withGrid: FloorGeometry = { ...geometry(), grid: { x: [{ name: "X1", x: 2600, at_mm: 0 }, { name: "X2", x: 4420, at_mm: 1820 }], y: [{ name: "Y1", y: 9880, at_mm: 0 }] } };
  expect(drawingOrigin(withGrid)).toEqual([-2600, 9880]);
  // 通り芯が無ければ、名前付きの点から。
  const withPoint: FloorGeometry = { ...geometry(), points: [{ name: "P1", x: 7150, y: 7150, doc_x: 4550, doc_y: 2730 }] };
  expect(drawingOrigin(withPoint)).toEqual([-2600, 9880]);
  // 片方の向きの通り芯しか無いときは、分かる向きだけ。
  const onlyX: FloorGeometry = { ...geometry(), grid: { x: [{ name: "X1", x: 2600, at_mm: 0 }], y: [] } };
  expect(drawingOrigin(onlyX)).toEqual([-2600, null]);
  // 手がかりが無ければ、分からない。
  expect(drawingOrigin(geometry())).toEqual([null, null]);
  expect(drawingOrigin(null)).toEqual([null, null]);
});

test("図の原点が動いたら、同じ場所を見続けるようにカメラを直す", () => {
  const cam = { cx: 6000, cy: 4000, zoom: 0.5 };
  // 図が左へ 3000 mm 広がると、原点の x が 3000 小さくなる。同じ場所は、図の座標で 3000 右に来る。
  expect(rebaseCamera(cam, [-2600, 9880], [-5600, 9880])).toEqual({ cx: 9000, cy: 4000, zoom: 0.5 });
  // 図が上へ 1000 mm 広がると、原点の y が 1000 大きくなる。同じ場所は、図の座標で 1000 下に来る。
  expect(rebaseCamera(cam, [-2600, 9880], [-2600, 10880])).toEqual({ cx: 6000, cy: 5000, zoom: 0.5 });
  // 原点が分からない向きは、動かさない。
  expect(rebaseCamera(cam, [null, 9880], [-5600, 10880])).toEqual({ cx: 6000, cy: 5000, zoom: 0.5 });
  expect(rebaseCamera(cam, [-2600, 9880], [null, null])).toEqual(cam);
});

test("色の値が範囲の外でも、0〜255 に収める", () => {
  expect(parseColor("color(srgb 1.2 0.5 0)")).toEqual([255, 128, 0]);
  expect(parseColor("rgb(300, 20, 10)")).toEqual([255, 20, 10]);
});

test("canvas に塗らせて色を解く。canvas が読めない表記は、読めなかったと分かる", () => {
  // 偽の canvas。`known` の表記だけを受け付け、ほかは fillStyle を変えない（本物の canvas と同じ振る舞い）。
  const fake = (known: Record<string, [number, number, number, number]>) => {
    let style = "#000000";
    let painted: [number, number, number, number] = [0, 0, 0, 0];
    return {
      get fillStyle() { return style; },
      set fillStyle(value: string) { if (value.startsWith("#") || value in known) style = value; },
      fillRect() { painted = known[style] ?? [1, 2, 3, 255]; },
      getImageData: () => ({ data: painted }),
    };
  };
  expect(paintColor("oklch(0.16 0.02 80)", fake({ "oklch(0.16 0.02 80)": [18, 12, 4, 255] }))).toEqual([18, 12, 4]);
  // 受け付けられなかった表記。目印の色のまま塗った結果を、色として返さない。
  expect(paintColor("no-such-color", fake({}))).toBeNull();
  // 透明に解けた色。
  expect(paintColor("oklch(0 0 0 / 0)", fake({ "oklch(0 0 0 / 0)": [0, 0, 0, 0] }))).toBeNull();
  // 空の表記と、canvas が使えないとき。
  expect(paintColor("", fake({}))).toBeNull();
  expect(paintColor("rgb(1, 2, 3)", null)).toBeNull();
});
