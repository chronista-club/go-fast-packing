// 語彙の決まり（AGENTS.md、2026-11-15 裁定）: 利用者の Claude / Codex / Gemini CLI は「Agent」と書く。「相棒」「エージェント」「AI」とは書かない。
// 画面の文言・Agent へ渡す文・注釈・テストの期待値を、まとめて見張る。画面（ui/src）のほか、検査スクリプト、native と crates の Rust も読む。
import { expect, test } from "bun:test";
import { lstatSync, readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";

const repo = join(import.meta.dir, "../../../../..");
const files = (dir: string, wanted: RegExp): string[] => readdirSync(dir).flatMap((name) => {
  const path = join(dir, name);
  const stat = lstatSync(path);
  if (stat.isSymbolicLink()) return [];
  if (stat.isDirectory()) return name === "target" || name === "node_modules" ? [] : files(path, wanted);
  return wanted.test(name) ? [path] : [];
});
const ui = files(join(repo, "apps/desktop/ui/src"), /\.(tsx?|css)$/);
const scripts = files(join(repo, "apps/desktop/ui/scripts"), /\.mjs$/);
const native = files(join(repo, "apps/desktop/native/src"), /\.rs$/);
const crates = files(join(repo, "crates"), /\.rs$/);
// このファイルは、見張る語そのものを書くので除く。
const own = (paths: string[]) => paths.filter((path) => path !== import.meta.path);
const sources = own([...ui, ...scripts, ...native, ...crates]);
// デスクトップの 3 つの範囲。相手を AI と書かないことは、ここだけで見る（crates には技術の総称としての AI がある）。
const desktop = own([...ui, ...scripts, ...native]);
const hits = (pattern: RegExp, texts: [string, string][]): string[] => texts.flatMap(([name, text]) => text.split("\n")
  .flatMap((line, index) => pattern.test(line) ? [`${name}:${index + 1}: ${line.trim().slice(0, 80)}`] : []));
const lines = (pattern: RegExp, paths: string[] = sources): string[] => hits(pattern, paths.map((path) => [relative(repo, path), readFileSync(path, "utf8")]));

// 単独の「エージェント」だけを見つける。前か後ろにカタカナ（長音を含む）が続く複合語
// （「ユーザーエージェント」= HTTP の User-Agent、「サブエージェント」「エージェントレス」など）は別の語として見ない。
// 中黒で区切った並び（「GUI・エージェント・外部」）は、単独の語として見つける。網羅ではない。
const OLD_NAMES = /相棒|(?<![ァ-ヺー])エージェント(?![ァ-ヺー])/;
// 語としての AI。相手は Agent と書くので、デスクトップの範囲では使わない。役割名「AI 積算士」と、識別子の一部（`OpenAI`）は対象にしない。
const AI_WORD = /(?<![A-Za-z0-9_])AI(?![A-Za-z0-9_])(?! 積算士)/;
// 語としての Agent だけを見る。`Actor::Agent` や `UserAgent`、`User-Agent`、`AgentHost`、`Agent::Foo`、`Agent.toml` のような識別子・ヘッダ名・ファイル名の一部は対象にしない。
// 語としての Agent が和文に直接つけば、後ろに語が続く名前（「のAgent SDK」）でも落とす。決まりどおり空きを入れる。
const JAPANESE = "[ぁ-ゖァ-ヺー々一-鿿]";
const PACKED = new RegExp(`(?:${JAPANESE}|\\u3000)Agent(?![A-Za-z0-9_:.\\-])|(?<![A-Za-z0-9_:.\\-])Agent(?:${JAPANESE}|\\u3000)`);
// 入れ物（チャットパネル）を Agent と呼ぶ、決まった言い回し。相手の話としても読める言い方（開く・閉じる・位置・幅）は入れない。網羅ではない。
const CONTAINER = /Agent (?:の)?(?:レール|パネル)|Agent の(?:開閉|左右)|Agent を畳[むんま]|「Agent は常駐」|Agent チャット/;
// 頼むボタンの名前に相手の名（Agent）を入れない（「チャットで頼む」と書く）。複数行の JSX ボタンも検査する。
const ASK_BUTTON = /(?:<(?:button|CUButton)\b[^>]*>[^<\n]*|label:\s*"[^"\n]*|（)Agent (?:に|へ|で)頼む/;
const ASK_BUTTON_MULTILINE = /<(?:button|CUButton)\b[^>]*>[^<]*Agent (?:に|へ|で)頼む/;
const textHits = (pattern: RegExp, paths: string[]): string[] => paths.flatMap((path) => {
  const text = readFileSync(path, "utf8");
  return pattern.test(text) ? [relative(repo, path)] : [];
});

test("見張る範囲に、画面・検査スクリプト・native・crates のソースが入っている", () => {
  expect(ui.length).toBeGreaterThan(50);
  expect(scripts.length).toBeGreaterThan(5);
  expect(native.length).toBeGreaterThan(10);
  expect(crates.length).toBeGreaterThan(50);
});

test("古い呼び名（相棒・エージェント）が残っていない", () => {
  expect(lines(OLD_NAMES)).toEqual([]);
});

test("Agent は和文と半角の空きで分ける（「Agentが」「をAgent」と詰めない、全角の空きも使わない）", () => {
  expect(lines(PACKED)).toEqual([]);
});

test("入れ物を Agent と呼ぶ決まった言い回し（レール・パネル・開閉・左右・畳む、「Agent は常駐」、Agent チャット）が無い", () => {
  expect(lines(CONTAINER)).toEqual([]);
});

test("デスクトップの画面・検査スクリプト・native に、語としての AI が無い（相手は Agent と書く）", () => {
  expect(desktop.length).toBeGreaterThan(70);
  expect(lines(AI_WORD, desktop)).toEqual([]);
});

test("頼むボタンの名前に Agent を入れない（「チャットで頼む」と書く）", () => {
  expect(lines(ASK_BUTTON, own(ui))).toEqual([]);
  expect(textHits(ASK_BUTTON_MULTILINE, own(ui))).toEqual([]);
});

test("見張りの式は違反を落とし、識別子と別の語は落とさない", () => {
  const sample = (text: string, pattern: RegExp) => hits(pattern, [["例", text]]).length;
  // 落とすもの
  expect(sample("// 相棒に頼む", OLD_NAMES)).toBe(1);
  expect(sample("// エージェントが書く", OLD_NAMES)).toBe(1);
  expect(sample("// Agentが直す", PACKED)).toBe(1);
  expect(sample("// 文書をAgentに渡す", PACKED)).toBe(1);
  expect(sample("// Claude のAgent SDK", PACKED)).toBe(1);
  expect(sample("// AIエージェントに頼む", OLD_NAMES)).toBe(1);
  expect(sample("// 「エージェント」と書く", OLD_NAMES)).toBe(1);
  expect(sample("// GUI・エージェント・外部", OLD_NAMES)).toBe(1);
  expect(sample("// 「Agentが」", PACKED)).toBe(1);
  expect(sample("// Agent\u3000が直す", PACKED)).toBe(1);
  expect(sample("// \u3000Agent が直す", PACKED)).toBe(1);
  for (const text of ["Agent レール", "Agent のレール", "Agent のパネル", "Agent の開閉", "Agent の左右", "Agent を畳む", "Agent を畳んで", "「Agent は常駐」という原理", "Agent チャットの幅"])
    expect(sample(`// ${text}`, CONTAINER)).toBe(1);
  expect(sample('<CUButton onClick={ask}>この修正を Agent に頼む</CUButton>', ASK_BUTTON)).toBe(1);
  expect(sample('label: "資料を束ねる（Agent に頼む）"', ASK_BUTTON)).toBe(1);
  expect(sample('<CUButton onClick={ask}>この修正をチャットで頼む</CUButton>', ASK_BUTTON)).toBe(0);
  expect(ASK_BUTTON_MULTILINE.test('<CUButton\n  onClick={ask}\n>\n  この修正を Agent に頼む\n</CUButton>')).toBe(true);
  expect(ASK_BUTTON_MULTILINE.test('<CUButton\n  onClick={ask}\n>\n  この修正をチャットで頼む\n</CUButton>')).toBe(false);
  // 落とさないもの
  expect(sample("// HTTP のユーザーエージェントを付ける", OLD_NAMES)).toBe(0);
  expect(sample("// 履歴は Actor::Agentとして積む", PACKED)).toBe(0);
  expect(sample("// reqwest の UserAgentヘッダ", PACKED)).toBe(0);
  expect(sample("// User-Agentヘッダを付ける", PACKED)).toBe(0);
  expect(sample("// HTTP のユーザエージェント", OLD_NAMES)).toBe(0);
  expect(sample("// サブエージェントの会話は混ぜない", OLD_NAMES)).toBe(0);
  expect(sample("// エージェントレスで監視する。エージェントベースの設計", OLD_NAMES)).toBe(0);
  expect(sample("// 使用するAI", AI_WORD)).toBe(1);
  expect(sample("// AI からの通知", AI_WORD)).toBe(1);
  expect(sample("// AI 積算士に頼む。OpenAI Codex。FAIL", AI_WORD)).toBe(0);
  expect(sample("// 型はAgent::Foo を使う。設定はAgent.toml にある", PACKED)).toBe(0);
  expect(sample("// 常駐のAgentHost を起こす", PACKED)).toBe(0);
  expect(sample("// Agent が直す。Agent に頼む。（Agent）", PACKED)).toBe(0);
  expect(sample("// Agent とのチャットを開く。Agent が開いた文書", CONTAINER)).toBe(0);
  for (const text of ["Agent を開始する前に MCP を注入する", "Agent を開発する人", "Agent の幅の広さに頼る", "Agent の位置づけは相手そのもの", "停止ボタンは Agent を閉じる", "Agent は常駐しないので毎回起こす"])
    expect(sample(`// ${text}`, CONTAINER)).toBe(0);
});
