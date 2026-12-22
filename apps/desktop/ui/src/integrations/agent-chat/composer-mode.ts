/**
 * チャット入力モード（VP の `ComposerMode` と同契約）および
 * 応答後送信キュー（generic follow-up queue）の純関数ロジック。
 *
 * - Idle: Enter / 主ボタン = 「送信」
 * - SteerStreaming (`claude` / `agy`): Enter / 主ボタン = 「今すぐ送信」（即時割り込み送信）、副ボタン = 「応答後に送信」
 * - QueueOnlyStreaming (`codex` 等): Enter / 主ボタン = 「応答後に送信」（そのまま入力して Enter で予約、応答完了で自動送信）
 */

export type ComposerMode = "idle" | "steer_streaming" | "queue_only_streaming";

export const STEER_ENGINES = ["claude", "agy"] as const;

export function supportsSteer(engine: string | null | undefined): boolean {
  return engine === "claude" || engine === "agy";
}

export function composerModeOf(
  busy: boolean,
  engine: string | null | undefined,
  stopping = false,
): ComposerMode {
  if (!busy) return "idle";
  if (stopping) return "queue_only_streaming";
  return supportsSteer(engine) ? "steer_streaming" : "queue_only_streaming";
}

/** 応答完了として次の応答後送信キューを流してよいイベント種別（停止・エラー・承認待ち・異常終了は除外）。 */
export function isTurnClosingForFollowup(kind: string): boolean {
  return kind === "turn_completed";
}

export interface FollowupImage {
  media_type: string;
  data: string;
}

export interface FollowupItem {
  id: string;
  text: string;
  images: FollowupImage[];
}

export function enqueueFollowup(
  map: ReadonlyMap<string, readonly FollowupItem[]>,
  projectId: string,
  item: FollowupItem,
): Map<string, FollowupItem[]> {
  const next = new Map<string, FollowupItem[]>();
  for (const [k, v] of map) next.set(k, [...v]);
  const list = next.get(projectId) ?? [];
  list.push(item);
  next.set(projectId, list);
  return next;
}

export function removeFollowup(
  map: ReadonlyMap<string, readonly FollowupItem[]>,
  projectId: string,
  id: string,
): Map<string, FollowupItem[]> {
  const current = map.get(projectId);
  if (!current?.length) return new Map(Array.from(map, ([k, v]) => [k, [...v]]));
  const next = new Map<string, FollowupItem[]>();
  for (const [k, v] of map) {
    if (k === projectId) {
      const filtered = v.filter((item) => item.id !== id);
      if (filtered.length > 0) next.set(k, filtered);
    } else {
      next.set(k, [...v]);
    }
  }
  return next;
}

export function dequeueFollowup(
  map: ReadonlyMap<string, readonly FollowupItem[]>,
  projectId: string,
): { next: Map<string, FollowupItem[]>; item: FollowupItem | null } {
  const current = map.get(projectId);
  if (!current?.length) {
    return { next: new Map(Array.from(map, ([k, v]) => [k, [...v]])), item: null };
  }
  const [head, ...rest] = current;
  const next = new Map<string, FollowupItem[]>();
  for (const [k, v] of map) {
    if (k === projectId) {
      if (rest.length > 0) next.set(k, rest);
    } else {
      next.set(k, [...v]);
    }
  }
  return { next, item: head };
}
