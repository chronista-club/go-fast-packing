import { createEffect, onCleanup } from "solid-js";
import { useEditorHost, type EditorField, type EditorHostConfig } from "@chronista-club/creo-ui-editor-host";
import fields from "../../../appearance-fields.json";
import type { Values } from "./appearance-window";
import { appearanceRegionOf } from "./route";

export { appearanceRegionOf };

export const appearanceHostConfig: EditorHostConfig = {
  exposeConsole:false,
  discoverComponents:false,
  selectionRoot:() => null,
  localStorageNamespace:"gfp-appearance",
};

/** 本体と操作窓で同じ項目を使う。変更の正本・保存は本体が持つ。 */
export function useAppearanceFields(values: () => Values, changed: (id: string, value: string | number, snapshot: Values) => void) {
  const host = useEditorHost();
  const extras: EditorField[] = fields.filter(field => field.type === "color" && !host.getField(field.id)).map(field => {
    const cssVar = field.cssVar!;
    const initial = getComputedStyle(document.documentElement).getPropertyValue(cssVar).trim();
    return {id:field.id,label:field.label,type:"color",semantic:"global",scope:"token",initial,persistence:"ephemeral",
      apply:(value:string) => {
        if (!value || value === initial) document.documentElement.style.removeProperty(cssVar);
        else document.documentElement.style.setProperty(cssVar,value);
      }};
  });
  const unregister = host.register(extras);
  const registered = host.fields();
  for (const field of registered) {
    const meta = fields.find(item => item.id === field.id);
    if (meta) field.label = meta.label;
  }
  const snapshot = (): Values => Object.fromEntries(registered
    .filter(field => !Object.is(host.getValue(field.id),field.initial))
    .map(field => [field.id,host.getValue<string | number>(field.id)!]));
  createEffect(values, next => {
    // 相対調整を先、個別の指定を後に適用する。
    for (const field of registered) host.setValue(field.id,field.initial,{silent:true});
    for (const field of registered) if (Object.hasOwn(next,field.id)) host.setValue(field.id,next[field.id],{silent:true});
  });
  const unsubscribe = host.onAnyChange((id,value) => changed(id,value as string | number,snapshot()));
  onCleanup(() => {
    unsubscribe();
    for (const field of registered) {
      if (field.cssVar) document.documentElement.style.removeProperty(field.cssVar);
      field.apply?.(field.initial);
    }
    unregister();
  });
  return host;
}

export function acceptsAppearanceValue(id: string, value: unknown): value is string | number {
  const field = fields.find(item => item.id === id);
  if (!field) return false;
  if (field.type === "number") return typeof value === "number" && Number.isFinite(value) && value >= field.min! && value <= field.max!;
  return typeof value === "string" && value.length <= 128 && (/^#[0-9a-f]{3,8}$/i.test(value) || /^oklch\([\d.%\s/+-]+\)$/.test(value));
}
