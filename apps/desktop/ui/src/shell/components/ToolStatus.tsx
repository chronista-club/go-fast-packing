import { mcpDotClass, mcpRowLabel, planDotClass, planRowLabel, type McpRowState } from "../../integrations/agent-chat/echoes";
export default function ToolStatus(props: {mcp: McpRowState; planLive: string | null}) {
 return <div class="settings-tools">
      <div
        class="sidebar-conn"
        title={
          props.mcp.auth?.local_binary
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
      </div>
      {/* 図面 MCP 行（design 16）。案件フォルダを紐付けた会話でだけ注入される。 */}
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
