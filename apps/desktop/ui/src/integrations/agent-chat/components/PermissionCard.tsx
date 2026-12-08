import { Show } from "solid-js";
import {
  denyMessage,
  permissionInputBody,
  sessionScopedSuggestions,
  type PermissionDecision,
  type PermissionRequest,
} from "../echoes";

interface PermissionCardProps {
  req: PermissionRequest;
  onDecide: (decision: PermissionDecision) => void;
}

export default function PermissionCard(props: PermissionCardProps) {
  const label = () => props.req.display_name ?? props.req.tool_name;
  const always = () => sessionScopedSuggestions(props.req);

  return (
    <div class="echoes-permission">
      <div class="echoes-permission-head">
        <span class="echoes-permission-icon">🔐</span>
        <span class="echoes-permission-title">確認</span>
        <span class="echoes-permission-tool">{label()}</span>
      </div>
      <Show when={props.req.description}>
        <div class="echoes-permission-desc">{props.req.description}</div>
      </Show>
      {/* input は省略せず全文（要約で危険な部分が隠れると承認の意味が消える）。 */}
      <pre class="echoes-permission-body">{permissionInputBody(props.req)}</pre>
      <div class="echoes-permission-actions">
        <button
          class="echoes-permission-btn allow"
          onClick={() => props.onDecide({ behavior: "allow" })}
        >
          許可
        </button>
        <Show when={always()}>
          {(sugg) => (
            <button
              class="echoes-permission-btn always"
              title="この会話の間は同じ操作を確認しません（設定ファイルには書き込みません）"
              onClick={() =>
                props.onDecide({ behavior: "allow", updated_permissions: sugg() })
              }
            >
              この会話では許可
            </button>
          )}
        </Show>
        <button
          class="echoes-permission-btn deny"
          title="理由が Agent に伝わり、別の手段を検討します"
          onClick={() => props.onDecide({ behavior: "deny", message: denyMessage() })}
        >
          拒否
        </button>
      </div>
    </div>
  );
}
