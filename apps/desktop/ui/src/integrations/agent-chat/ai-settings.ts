import {
  emptyChatState,
  foldInto,
  type EchoesEvent,
  type EngineId,
} from "./echoes";
export interface SettingsState {
  engine: EngineId | null;
  pending: string | null;
  error: string | null;
  installed: { claude: boolean; codex: boolean; agy?: boolean } | null;
  /** 保存済みのテーマ（native の settings.kdl）。null = 未保存または未取得（既定を使う）。 */
  theme: string | null;
  /** テーマの保存待ち。Agent の選択の保存待ち（pending）とは独立させる（互いの結果で解けない）。 */
  themePending: string | null;
  themeError: string | null;
}
export interface SettingsEvent {
  request_id: string;
  engine: EngineId;
  error: string | null;
  installed: { claude: boolean; codex: boolean; agy?: boolean };
  /** 旧 native は送らない。 */
  theme?: string | null;
  /** 実務利用に関する免責確認済みフラグ（native の workspace root に保存）。 */
  disclaimer_accepted?: boolean;
}
export const emptySettings = (): SettingsState => ({
  engine: null,
  pending: null,
  error: null,
  installed: null,
  theme: null,
  themePending: null,
  themeError: null,
});
export function receiveSettings(
  state: SettingsState,
  event: SettingsEvent,
): SettingsState {
  // テーマの保存結果。失敗は確定値を変えずテーマのエラーに出す。
  if (state.themePending != null && state.themePending === event.request_id) {
    return {
      ...state,
      theme: event.error ? state.theme : (event.theme ?? state.theme),
      themePending: null,
      themeError: event.error,
    };
  }
  if (state.pending !== event.request_id) return state;
  return {
    ...state,
    engine: event.engine,
    error: event.error,
    pending: null,
    installed: event.installed,
    theme: event.theme ?? null,
  };
}
export function historyState(events: EchoesEvent[]) {
  const state = emptyChatState();
  for (const event of events) foldInto(state, event);
  state.streaming = false;
  state.pendingPermissions = [];
  return state;
}
export function requestId() {
  return Array.from(crypto.getRandomValues(new Uint32Array(4)), (n) =>
    n.toString(16),
  ).join("-");
}
