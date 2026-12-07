import type { FlagView, ItemView } from "./estimate";

export function recordedQuantity(item:ItemView):string {
  const evidence=item.quantity_evidence;
  if(!evidence)return "数量の記録有無を未取得";
  if(evidence.value==null)return "数量欄は未記録";
  if(!Number.isFinite(evidence.value))return "数量の値が不正";
  // 保存値の桁を表示で丸め落とさない。指数表記も0へ変換しない。
  return `${String(evidence.value)} ${evidence.unit?.trim()||"（単位未記録）"}${evidence.value===0?" · 保存値0":""}`;
}
export function certainty(value:string|null|undefined):string {
  return value==="confirmed"?"確定":value==="assumed"?"推定":value==="placeholder"?"仮置き":value?`不明な確度（${value}）`:"未記録";
}
export function quantityCertainty(item:ItemView):string {
  const evidence=item.quantity_evidence;
  if(!evidence)return "数量確度の記録有無を未取得";
  if(evidence.confidence!=null)return `数量の確度: ${certainty(evidence.confidence)}`;
  if(evidence.legacy_confidence!=null)return `数量・単価未分離（旧共通確度: ${certainty(evidence.legacy_confidence)}）`;
  return "数量確度は未記録";
}
/** 自由文や部分IDでは対象を推測しない。field契約で直接指された数量関連欄だけ。 */
export function quantityFlags(flags:FlagView[],id:string):FlagView[] {
  const fields=["quantity","unit","quantity_confidence","confidence","sources","note"].map(field=>`items.${id}.${field}`);
  return flags.filter(flag=>flag.field!=null&&fields.includes(flag.field));
}
