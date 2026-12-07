import { createMemo, createSignal, For, onCleanup, onSettled, Show } from "solid-js";
import { EditorHostProvider } from "@chronista-club/creo-ui-editor-host";
import { applyTheme, THEMES } from "../../shared/theme";
import { requestId } from "../../integrations/agent-chat/ai-settings";
import { appearanceHostConfig, useAppearanceFields } from "../appearance-fields";
import OklchColorInput from "./OklchColorInput";
import { postAppearanceWindow, type AppearanceAction, type AppearanceIntent, type AppearanceState, type AppearanceView } from "../appearance-window";

/** 操作窓には業務画面・Chat・永続保存をmountしない。 */
export default function AppearancePanel() {
  document.documentElement.dataset.appearanceWindow = "true";
  document.title = "GFPエディタ";
  const client_id = requestId();
  let seq = 0;
  const [view,setView] = createSignal<AppearanceView>();
  const [edits,setEdits] = createSignal<AppearanceAction[]>([]);
  const receive = (event: Event) => {
    const next = (event as CustomEvent<AppearanceView>).detail;
    if (!next || next.version <= (view()?.version ?? -1)) return;
    setEdits(pending => pending.filter(action => action.epoch === next.epoch && action.theme === next.theme
      && !(next.ack?.client_id === client_id && action.seq <= next.ack.seq)));
    setView(next);
  };
  const send = (intent: AppearanceIntent) => {
    const current = view();
    if (!current) return;
    const action: AppearanceAction = {...intent,client_id,seq:++seq,theme:current.theme,epoch:current.epoch};
    // 未ackの入力を重ね、途中のsnapshotで色を巻き戻さない。
    if (intent.intent === "set" || intent.intent === "reset_field") setEdits(pending => [...pending,action]);
    postAppearanceWindow({type:"action",action});
  };
  const state = createMemo<AppearanceState>(() => {
    const current = view()?.state;
    if (!current) return {saved:{},draft:{},loaded:false,busy:null,error:null};
    const draft = {...current.draft};
    for (const action of edits()) {
      if (action.intent === "set") draft[action.field] = action.value;
      if (action.intent === "reset_field") delete draft[action.field];
    }
    return {...current,draft};
  });
  window.addEventListener("gfp:appearance-view",receive);
  onSettled(() => postAppearanceWindow({type:"ready"}));
  onCleanup(() => window.removeEventListener("gfp:appearance-view",receive));
  const context = createMemo(() => view() ? `${view()!.theme}:${view()!.epoch}` : undefined);
  return <div class="appearance-overview">
    <nav class="appearance-breadcrumb" aria-label="パンくず"><ol><li>GFPエディタ</li><li aria-current="page">外観</li></ol></nav>
    <main class="appearance-content">
      <Show when={context()} keyed fallback={<p class="appearance-loading" role="status">GFPの外観を読み込んでいます…</p>}>{contextId => {
        const theme = contextId.split(":")[0];
        applyTheme(theme);
        return <EditorHostProvider config={{...appearanceHostConfig,initialMode:"on"}}>
          <AppearanceControls theme={theme} state={state} send={send}
            view={view} themeSaving={!!view()?.themeSaving} themeError={view()?.themeError ?? null} />
        </EditorHostProvider>;
      }}</Show>
    </main>
  </div>;
}

function AppearanceControls(props: {view:()=>AppearanceView|undefined;theme:string;themeSaving:boolean;themeError:string|null;state:()=>AppearanceState;send:(intent:AppearanceIntent)=>void}) {
  const [name,setName] = createSignal("");
  const host = useAppearanceFields(() => props.state().draft, () => {});
  const offMode = host.onModeChange(mode => { if (mode === "off") postAppearanceWindow({type:"close"}); });
  onCleanup(offMode);
  const baseField = "color.surface.bg.base";
  const baseInitial = String(host.getField(baseField)?.initial ?? "#151515");
  const subtleField = "color.surface.bg.subtle";
  const subtleInitial = String(host.getField(subtleField)?.initial ?? "rgba(255, 255, 255, 0.02)");
  const [sidebarInvalid,setSidebarInvalid] = createSignal(false);
  const [baseInvalid,setBaseInvalid] = createSignal(false);
  const [headerInvalid,setHeaderInvalid] = createSignal(false);
  const dirty = () => {
    const {draft,saved} = props.state();
    if (props.view()?.presets[props.view()!.preset] !== props.theme) return true;
    return [...new Set([...Object.keys(draft),...Object.keys(saved)])].some(key => draft[key] !== saved[key]);
  };
  return <>
    <section class="appearance-background appearance-presets" aria-label="名前付き外観">
      <label>保存した外観 <select aria-label="保存した外観" value={props.view()?.preset ?? "fuji"}
        disabled={!props.view()?.catalogLoaded || props.view()?.catalogBusy}
        onChange={event => props.send({intent:"choose_preset",name:event.currentTarget.value})}>
        <For each={Object.keys(props.view()?.presets ?? {})}>{name => <option value={name}>{name}</option>}</For>
      </select></label>
      <label>新しい名前 <input aria-label="新しい外観の名前" value={name()} placeholder="例: evening" maxlength={48} onInput={event => setName(event.currentTarget.value)} /></label>
      <button disabled={!props.state().loaded || !!props.state().busy || props.view()?.catalogBusy || !/^[a-z0-9_-]{1,48}$/.test(name()) || Object.hasOwn(props.view()?.presets ?? {},name()) || baseInvalid() || headerInvalid() || sidebarInvalid()}
        onClick={() => props.send({intent:"create_preset",name:name()})}>名前を付けて保存</button>
      <p>現在の外観を別名で保存します。名前には半角英小文字・数字・ハイフン・アンダースコアを使えます。</p>
      <Show when={name() && Object.hasOwn(props.view()?.presets ?? {},name())}><p role="alert">同じ名前の外観があります。</p></Show>
      <button disabled={!props.state().loaded || !!props.state().busy || props.view()?.catalogBusy || baseInvalid() || headerInvalid() || sidebarInvalid()}
        onClick={() => props.send({intent:"update_default"})}>現在の外観でdefaultを更新</button>
      <p>defaultの保存内容は、このボタンで必要なときに更新します。</p>
      <Show when={props.view()?.catalogMessage}><p role="status">{props.view()?.catalogMessage}</p></Show>
      <Show when={props.view()?.catalogBusy}><p role="status">外観一覧を処理中…</p></Show>
      <Show when={props.view()?.catalogError}><p role="alert">{props.view()?.catalogError}</p><button disabled={props.view()?.catalogBusy} onClick={() => props.send({intent:"reload_presets"})}>外観一覧を再読込</button></Show>
    </section>
    <details class="appearance-group" data-appearance-region="global" aria-labelledby="appearance-global-title" open>
      <summary><span id="appearance-global-title">アプリ全体</span></summary>
      <fieldset class="appearance-theme-choices">
        <legend>ベーステーマ</legend>
        <div class="theme-grid"><For each={THEMES}>{theme => <label class="theme-choice" title={theme.hint}>
          <input type="radio" name="editor-theme" value={theme.id} aria-label={theme.label} checked={props.theme === theme.id} onChange={() => props.send({intent:"choose_theme",theme_id:theme.id})} />
          <span class="theme-choice-text"><strong>{theme.label}</strong></span>
        </label>}</For></div>
        <p>選ぶとすぐ反映し、このPCに保存します。</p>
        <p data-theme-save-status role="status">{props.themeSaving ? "テーマを保存中…" : props.themeError ? "テーマは保存されていません" : ""}</p>
        <Show when={props.themeError}><p role="alert">{props.themeError}</p></Show>
      </fieldset>
      <AppearanceBackground field={baseField} label="背景色" inherited={() => baseInitial} state={props.state} send={props.send}
        onInvalid={setBaseInvalid} restoreLabel="保存した背景に戻す" resetLabel="テーマの背景に戻す" />
    </details>
    <details class="appearance-group" data-appearance-region="upEdge" aria-labelledby="appearance-header-title" open>
      <summary><span id="appearance-header-title">ヘッダ</span></summary>
      <AppearanceBackground field="color.header.background" label="ヘッダの背景色" state={props.state} send={props.send}
        inherited={() => String(props.state().draft[baseField] ?? baseInitial)} onInvalid={setHeaderInvalid}
        description="案件名とツール切替が並ぶ部分の背景です。"
        restoreLabel="保存したヘッダの背景に戻す" resetLabel="アプリ全体の背景に合わせる" />
    </details>
    <details class="appearance-group" data-appearance-region="leftEdge" aria-labelledby="appearance-sidebar-title" open>
      <summary><span id="appearance-sidebar-title">サイドバー</span></summary>
      <AppearanceBackground field="color.sidebar.background" label="サイドバーの背景色" state={props.state} send={props.send}
        inherited={() => String(props.state().draft[subtleField] ?? subtleInitial)} onInvalid={setSidebarInvalid}
        description="案件一覧や設定が並ぶ左側の背景です。"
        restoreLabel="保存したサイドバーの背景に戻す" resetLabel="標準のサイドバー背景に戻す" />
    </details>
    <section class="appearance-background">
      <p>変更はすぐ反映します。「外観を保存」で選択中の名前へ各パネルの調整を上書き保存します。</p>
      <button disabled={!props.state().loaded || !!props.state().busy || (!dirty() && props.view()?.presets[props.view()!.preset] === props.theme) || props.view()?.catalogBusy || baseInvalid() || headerInvalid() || sidebarInvalid()} onClick={() => props.send({intent:"save"})}>外観を保存</button>
      <p data-appearance-status role="status">{props.state().busy === "save" ? "保存中…" : props.state().busy === "get" ? "読込中…" : !props.state().loaded ? "外観は未読込です" : dirty() ? "未保存の調整があります" : "保存済みの外観を表示中"}</p>
      <Show when={props.state().error}><p role="alert">{props.state().error}</p><button disabled={!!props.state().busy} onClick={() => props.send({intent:"reload"})}>外観を再読込</button></Show>
    </section>
  </>;
}

function AppearanceBackground(props: {field:string;label:string;inherited:()=>string;state:()=>AppearanceState;send:(intent:AppearanceIntent)=>void;onInvalid:(invalid:boolean)=>void;restoreLabel:string;resetLabel:string;description?:string}) {
  const background = () => String(props.state().draft[props.field] ?? props.inherited());
  const [invalid,setInvalid] = createSignal(false);
  const [resetVersion,setResetVersion] = createSignal(0);
  const change = (value: string) => props.send({intent:"set",field:props.field,value});
  const restore = () => {
    setResetVersion(version => version + 1);
    const saved = props.state().saved[props.field];
    if (saved === undefined) props.send({intent:"reset_field",field:props.field});
    else change(String(saved));
  };
  return <section class="appearance-background" aria-label={props.label}>
    <h2>背景色</h2>
    <Show when={props.description}><p>{props.description}</p></Show>
    <Show when={props.state().loaded && props.state().busy !== "get"}>
      <OklchColorInput value={background()} label={props.label} resetVersion={resetVersion()} onChange={change}
        onInvalid={value => {setInvalid(value);props.onInvalid(value);}} />
      <div class="appearance-actions">
        <button disabled={!!props.state().busy || (!invalid() && props.state().draft[props.field] === props.state().saved[props.field])} onClick={restore}>{props.restoreLabel}</button>
        <button disabled={!!props.state().busy || (!invalid() && !Object.hasOwn(props.state().draft,props.field))} onClick={() => {setResetVersion(version => version + 1);props.send({intent:"reset_field",field:props.field});}}>{props.resetLabel}</button>
      </div>
    </Show>
  </section>;
}
