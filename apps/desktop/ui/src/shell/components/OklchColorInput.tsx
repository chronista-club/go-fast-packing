import { createEffect, createMemo, createSignal, For, onCleanup, Show } from "solid-js";
import { clampChroma, converter, displayable, formatHex, type Oklch } from "culori";

const toOklch = converter("oklch");
const decimal = (value: number) => Number(value.toFixed(6));
const cssColor = (color: Oklch) => `oklch(${decimal(color.l)} ${decimal(color.c)} ${decimal(color.h ?? 0)}${color.alpha !== undefined && color.alpha < 1 ? ` / ${color.alpha}` : ""})`;
const hexColor = (value: string) => formatHex(clampChroma(value,"oklch")) ?? "";
const channels = [
  {key:"l",label:"明るさ (L)",max:100,step:0.001,scale:100,digits:1},
  {key:"c",label:"鮮やかさ (C)",max:0.4,step:0.001,scale:1,digits:3},
  {key:"h",label:"色相 (H)",max:360,step:1,scale:1,digits:0},
] as const;

/** HEXは表示・入力用。開閉やsRGB近似の計算だけでは元の色を書き換えない。 */
export default function OklchColorInput(props: {value:string;label:string;resetVersion:number;onChange:(value:string)=>void;onInvalid:(invalid:boolean)=>void}) {
  const [open,setOpen] = createSignal(false);
  const [text,setText] = createSignal(hexColor(props.value));
  const [invalid,setInvalid] = createSignal(false);
  const color = createMemo(() => toOklch(props.value));
  const approximate = () => !displayable(props.value);
  createEffect(() => [props.value,props.resetVersion] as const, ([val]) => { setText(hexColor(val)); setInvalid(false); });
  createEffect(() => invalid(), val => props.onInvalid(val));
  onCleanup(() => props.onInvalid(false));
  const changeHex = (input: string) => {
    setText(input);
    const value = input.trim().toLowerCase();
    if (!/^#[0-9a-f]{6}$/.test(value)) { setInvalid(true); return; }
    setInvalid(false);
    setText(value);
    props.onChange(value);
  };
  const maximum = (channel: typeof channels[number]) => Math.max(channel.max,(color()?.[channel.key] ?? 0) * channel.scale);
  const changeChannel = (key: "l" | "c" | "h", value: number) => {
    const current = color();
    if (!current || !Number.isFinite(value)) return;
    const next = cssColor({...current,[key]:value});
    setInvalid(false);
    setText(hexColor(next));
    props.onChange(next);
  };
  const gradient = (channel: typeof channels[number]) => {
    const current = color();
    if (!current) return "none";
    // 色相の見本は無彩色でも読めるように一定の明るさ・鮮やかさで示す。
    const base = channel.key === "h" ? {...current,l:0.7,c:0.15,alpha:1} : {...current,alpha:1};
    const stops = Array.from({length:13},(_,i) => cssColor({...base,[channel.key]:maximum(channel) / channel.scale * i / 12}));
    return `linear-gradient(to right, ${stops.join(", ")})`;
  };
  return <div class="appearance-color-control">
    <div class="appearance-color-inputs">
      <button class="appearance-color-swatch" aria-label={`${props.label}を選ぶ`} aria-expanded={open() ? "true" : "false"} onClick={() => setOpen(value => !value)}>
        <span style={{"background-color":props.value}} />
      </button>
      <label class="appearance-hex"><span>HEX</span><input type="text" aria-label={`${props.label}の値`} placeholder="#RRGGBB" spellcheck={false}
        autocapitalize="off" autocomplete="off" value={text()} aria-invalid={invalid() ? "true" : "false"} onInput={event => changeHex(event.currentTarget.value)} /></label>
    </div>
    <Show when={invalid()}><p role="alert">色は # と6桁の英数字で入力してください（例: #283848）。</p></Show>
    <Show when={approximate()}><p data-color-approximation>HEXはsRGBでの近似色です。ピッカーでは元の色域を保ちます。</p></Show>
    <Show when={(color()?.alpha ?? 1) < 1}><p>透明度を含む色です。HEXを入力すると不透明な色になります。</p></Show>
    <Show when={open()}>
      <div class="appearance-oklch" role="group" aria-label={`${props.label}のOKLCHピッカー`}>
        <div class="appearance-oklch-title"><strong>OKLCH</strong><span>明るさ・鮮やかさ・色相</span></div>
        <For each={channels}>{channel => <label class="appearance-color-channel">
          <span>{channel.label}</span><output>{((color()?.[channel.key] ?? 0) * channel.scale).toFixed(channel.digits)}</output>
          <input type="range" aria-label={`${props.label}の${channel.label}`} min="0" max={maximum(channel)} step={channel.step}
            value={(color()?.[channel.key] ?? 0) * channel.scale} style={{background:gradient(channel)}} disabled={!color()}
            onInput={event => changeChannel(channel.key,Number(event.currentTarget.value) / channel.scale)} />
        </label>}</For>
        <code class="appearance-color-value">{props.value}</code>
      </div>
    </Show>
  </div>;
}
