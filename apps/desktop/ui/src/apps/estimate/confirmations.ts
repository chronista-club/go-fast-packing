export type AnswerStatus = "recorded" | "provisional" | "awaiting_design";
export interface Answer {text:string;status:AnswerStatus}
export interface Confirmation {id:string;question:string;evidence:string;item_ids:string[];answer:Answer|null}
export interface Version {revision:number;head:string|null}
export interface ConfirmationState {target:{project_id:string;session_id:string};current:Version}
export interface ConfirmationRequest {target:ConfirmationState["target"];expected:Version;operation_id:string;intent:{kind:"confirmation.add"|"confirmation.answer";reason:string;data:Record<string,unknown>}}
export const answerLabels: Record<AnswerStatus,string> = {recorded:"回答記録",provisional:"仮回答",awaiting_design:"設計確認待ち"};

/** WKWebViewの非secure originでも利用できるUUID v7。先頭48bitはUnixミリ秒。 */
export function confirmationId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  let timestamp=Date.now();
  for (let i=5;i>=0;i--) { bytes[i]=timestamp%256;timestamp=Math.floor(timestamp/256); }
  bytes[6] = (bytes[6] & 15) | 112; bytes[8] = (bytes[8] & 63) | 128;
  const hex = Array.from(bytes,b=>b.toString(16).padStart(2,"0")).join("");
  return `${hex.slice(0,8)}-${hex.slice(8,12)}-${hex.slice(12,16)}-${hex.slice(16,20)}-${hex.slice(20)}`;
}
