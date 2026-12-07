import { Show } from "solid-js";

export default function DisclaimerBanner(props: {
  accepted: boolean;
  onAccept: () => void;
}) {
  return (
    <Show when={!props.accepted}>
      <section
        class="disclaimer-banner"
        role="region"
        aria-label="実務利用に関する免責確認"
        style={{
          padding: "10px 14px",
          margin: "8px 12px 0",
          "border-radius": "8px",
          border: "1px solid var(--color-border-subtle, rgba(128,128,128,0.35))",
          background: "var(--color-surface-raised, rgba(128,128,128,0.08))",
          color: "var(--color-text-primary, inherit)",
          display: "flex",
          "align-items": "center",
          "justify-content": "space-between",
          gap: "12px",
          "font-size": "12px",
          "line-height": "1.5",
        }}
      >
        <p style={{ margin: "0" }}>
          <strong>実務利用に関する免責確認:</strong> GFP および接続された Agent の出力（図面・数量・積算・法令検索）は補助資料であり、法適合性・構造安全性・数値の正確性を保証しません。見積提出・契約・確認申請・施工に用いる前に、必ず有資格者・責任者が原図および最新法令と全数照合・検算してください。
        </p>
        <button
          type="button"
          onClick={() => props.onAccept()}
          style={{
            "white-space": "nowrap",
            "flex-shrink": "0",
            padding: "5px 12px",
            "border-radius": "6px",
            border: "1px solid var(--color-border-subtle, rgba(128,128,128,0.45))",
            background: "var(--color-surface-overlay, rgba(128,128,128,0.16))",
            color: "var(--color-text-primary, inherit)",
            cursor: "pointer",
            "font-size": "12px",
            "font-weight": "600",
          }}
        >
          確認しました
        </button>
      </section>
    </Show>
  );
}
