import { describe, expect, test } from "bun:test";
import type { SketchStateView } from "./plan";
import type { SourceFile } from "../../workspace/sources";
import {
  inferFloorFromSketchPath,
  resolveFloorSketch,
  sketchPendingCount,
  sketchReflectPrompt,
} from "./sketch-state";

const img = (path: string, iso: string): SourceFile => ({
  path,
  kind: "image",
  size: 1200,
  mtime_ms: Date.parse(iso),
  status: "listed",
});

describe("CAD SketchState（手書き取り込み・反映状態）", () => {
  test("ファイル名から階名を推測し、連番のみは推測しない", () => {
    expect(inferFloorFromSketchPath("手書き/sketch-1F-001.jpg")).toBe("1F");
    expect(inferFloorFromSketchPath("sketch-2F-003.png")).toBe("2F");
    expect(inferFloorFromSketchPath("sketch-001.jpg")).toBeNull();
    expect(inferFloorFromSketchPath("memo.jpg")).toBeNull();
  });

  test("未取込 → 未反映(pending) → 反映済み(synced) → 撮り直し差分あり(diff) を決定論で導出する", () => {
    const empty = resolveFloorSketch("1F", null, []);
    expect(empty.status).toBe("empty");
    expect(sketchReflectPrompt(empty, 910, false)).toBeNull();

    const files1 = [img("手書き/sketch-1F-001.jpg", "2026-12-21T01:00:00Z")];
    const pending = resolveFloorSketch("1F", null, files1);
    expect(pending.status).toBe("pending");
    expect(pending.latest?.path).toBe("手書き/sketch-1F-001.jpg");

    const appliedState: SketchStateView = {
      floors: [{
        floor: "1F",
        latest_path: "手書き/sketch-1F-001.jpg",
        latest_mtime_ms: Date.parse("2026-12-21T01:00:00Z"),
        applied_path: "手書き/sketch-1F-001.jpg",
        applied_mtime_ms: Date.parse("2026-12-21T01:00:00Z"),
        applied_at_ms: Date.parse("2026-12-21T01:05:00Z"),
        applied_plan_version: "sha256:v1",
        grid_module_mm: 910,
      }],
    };
    const synced = resolveFloorSketch("1F", appliedState, files1);
    expect(synced.status).toBe("synced");
    expect(synced.grid_module_mm).toBe(910);

    // 新しい撮り直しファイルが資料台帳に届くと自動で diff になる
    const files2 = [
      img("手書き/sketch-1F-002.jpg", "2026-12-21T02:00:00Z"),
      ...files1,
    ];
    const diff = resolveFloorSketch("1F", appliedState, files2);
    expect(diff.status).toBe("diff");
    expect(diff.latest?.path).toBe("手書き/sketch-1F-002.jpg");
    expect(diff.applied?.path).toBe("手書き/sketch-1F-001.jpg");

    const prompt = sketchReflectPrompt(diff, 910, true)!;
    expect(prompt).toContain("手書き/sketch-1F-001.jpg");
    expect(prompt).toContain("手書き/sketch-1F-002.jpg");
    expect(prompt).toContain("plan_patch");
    expect(prompt).toContain("910 mm");
  });

  test("案件全体の未反映階数を正しく集計する", () => {
    const files = [
      img("手書き/sketch-1F-001.jpg", "2026-12-21T01:00:00Z"),
      img("手書き/sketch-2F-001.jpg", "2026-12-21T01:10:00Z"),
    ];
    const state: SketchStateView = {
      floors: [{
        floor: "1F",
        latest_path: "手書き/sketch-1F-001.jpg",
        latest_mtime_ms: Date.parse("2026-12-21T01:00:00Z"),
        applied_path: "手書き/sketch-1F-001.jpg",
        applied_mtime_ms: Date.parse("2026-12-21T01:00:00Z"),
      }],
    };
    expect(sketchPendingCount(["1F", "2F"], state, files)).toBe(1);
  });

  test("他階のタグ付き手書きファイルは未取込の階へ漏れない", () => {
    const files = [img("手書き/sketch-1F-001.jpg", "2026-12-21T01:00:00Z")];
    const state: SketchStateView = {
      floors: [{
        floor: "1F",
        latest_path: "手書き/sketch-1F-001.jpg",
        latest_mtime_ms: Date.parse("2026-12-21T01:00:00Z"),
        applied_path: "手書き/sketch-1F-001.jpg",
        applied_mtime_ms: Date.parse("2026-12-21T01:00:00Z"),
      }],
    };
    const floor2 = resolveFloorSketch("2F", state, files);
    expect(floor2.status).toBe("empty");
    expect(floor2.latest).toBeNull();
    expect(sketchPendingCount(["1F", "2F"], state, files)).toBe(0);
  });
});
