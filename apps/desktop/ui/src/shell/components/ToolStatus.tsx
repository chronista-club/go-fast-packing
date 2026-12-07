import { Show } from "solid-js";
import { mcpDotClass, mcpIsLocal, mcpRowLabel, mcpShowsButton, planDotClass, planRowLabel, type McpRowState } from "../../integrations/agent-chat/echoes";
export default function ToolStatus(props: {mcp: McpRowState; planLive: string | null; onMcpLogin: () => void; onMcpLogout: () => void}) {
 const credentialed = () => props.mcp.auth?.credentialed === true;
 return <div class="settings-tools">
      <div
        class="sidebar-conn"
        title={
          // local は状態に加えて解決したパス（版違いの唯一の診断材料）も hover で見せる。
          mcpIsLocal(props.mcp) && props.mcp.auth?.local_binary
            ? `${mcpRowLabel(props.mcp)} — ${props.mcp.auth.local_binary}`
            : mcpRowLabel(props.mcp)
        }
      >
        <span
          class={["sidebar-conn-dot", { ok: mcpDotClass(props.mcp) === "ok", ng: mcpDotClass(props.mcp) === "ng" }]}
        />
        <span class="sidebar-conn-main">
          <span class="sidebar-conn-title">積算 MCP</span>
          <span class="sidebar-conn-meta">{mcpRowLabel(props.mcp)}</span>
        </span>
        <Show when={mcpShowsButton(props.mcp)}>
          <button
            class="sidebar-conn-btn"
            disabled={props.mcp.pending || props.mcp.auth == null}
            onClick={() => (credentialed() ? props.onMcpLogout() : props.onMcpLogin())}
            title={
              credentialed()
                ? "資格情報を削除する（チャットから積算ツールへの外部接続を解除する）"
                : "接続状態を再確認する"
            }
          >
            {credentialed() ? "Logout" : "Login"}
          </button>
        </Show>
      </div>
      {/* 図面 MCP 行（design 16）。鍵は無い。案件フォルダを紐付けた会話でだけ注入される。 */}
      <div
        class="sidebar-conn"
        title={
          props.mcp.auth?.local_plan_binary
            ? `${planRowLabel(props.mcp.auth, props.planLive)} — ${props.mcp.auth.local_plan_binary}`
            : planRowLabel(props.mcp.auth, props.planLive)
        }
      >
        <span
          class={["sidebar-conn-dot", {
            ok: planDotClass(props.mcp.auth, props.planLive) === "ok",
            ng: planDotClass(props.mcp.auth, props.planLive) === "ng",
          }]}
        />
        <span class="sidebar-conn-main">
          <span class="sidebar-conn-title">図面 MCP</span>
          <span class="sidebar-conn-meta">{planRowLabel(props.mcp.auth, props.planLive)}</span>
        </span>
      </div>
 </div>;
}
