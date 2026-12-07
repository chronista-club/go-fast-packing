export type Values = Record<string, string | number>;
export type AppearanceState = {
  saved: Values;
  draft: Values;
  loaded: boolean;
  busy: "get" | "save" | null;
  error: string | null;
};
export type AppearanceView = {
  preset: string;
  presets: Record<string,string>;
  catalogLoaded: boolean;
  catalogBusy: boolean;
  catalogError: string | null;
  catalogMessage: string | null;
  version: number;
  epoch: number;
  theme: string;
  themeSaving: boolean;
  themeError: string | null;
  state: AppearanceState;
  ack: { client_id: string; seq: number } | null;
};
export type AppearanceIntent =
  | { intent: "create_preset" | "choose_preset"; name: string }
  | { intent: "reload_presets" | "update_default" }
  | { intent: "choose_theme"; theme_id: string }
  | { intent: "set"; field: string; value: string | number }
  | { intent: "reset_field"; field: string }
  | { intent: "save" | "restore" | "reset" | "reload" };
export type AppearanceAction = AppearanceIntent & {
  client_id: string;
  seq: number;
  theme: string;
  epoch: number;
};
export function postAppearanceWindow(cmd:
  | { type: "open" | "close" | "ready" }
  | { type: "state"; state: AppearanceView }
  | { type: "action"; action: AppearanceAction }) {
  window.ipc?.postMessage(JSON.stringify({kind:"appearance_window",cmd}));
}
