import type { ItemConfidence, SourceRefView } from "./estimate";
import type { SavedStrategy } from "./strategy";
import type { ConfirmationState, Version } from "./confirmations";
export interface CalculationEvidence {note:string;sources:SourceRefView[];confidence:ItemConfidence}
export interface Dimension {mm:number;evidence:CalculationEvidence}
export interface Deduction {id:string;counterpart_item_id:string;x_mm:number;y_mm:number;width_mm:number;length_mm:number;evidence:CalculationEvidence}
export interface Slab {width:Dimension;length:Dimension;thickness:Dimension;deductions:Deduction[]}
export type CalculationInput={kind:"included";model:Slab}|{kind:"excluded";reason:string};
export interface CalculationDraft {revision:number;saved_revision:number;target:{id:string;name:string;unit:string};input:CalculationInput;strategy:SavedStrategy["confirmed"]}
export interface CalculationOutput {model:string;rule_version:number;formula:string;exact_mm3:string;raw_m3:string;candidate_m3:string;rounding:string;deductions:{id:string;exact_mm3:string}[];check:{method:string;exact_mm3:string;difference_mm3:string;tolerance_mm3:string}}
export interface Calculation {id:string;item_id:string;draft:CalculationDraft;result:{id:string;revision:number;saved_revision:number;draft:CalculationDraft;output:CalculationOutput}|null}
export interface CalculationReview {id:string;draft_changed:boolean;strategy_changed:boolean;upstream_changed:boolean;target_changed:boolean;missing_item_ids:string[];invalid_sources:boolean;basis_unconfirmed:boolean}
export interface CalculationRequest {target:ConfirmationState["target"];expected:Version;operation_id:string;intent:{kind:"quantity_calculation.save"|"quantity_calculation.calculate";reason:string;data:{id:string;item_id?:string;input?:CalculationInput;draft_revision?:number}}}
export type DimensionForm=Omit<Dimension,"mm">&{mm:string};
export type DeductionForm=Omit<Deduction,"x_mm"|"y_mm"|"width_mm"|"length_mm">&{x_mm:string;y_mm:string;width_mm:string;length_mm:string};
export interface CalculationForm {kind:"included"|"excluded";reason:string;model:{width:DimensionForm;length:DimensionForm;thickness:DimensionForm;deductions:DeductionForm[]}}
const copy=<T,>(value:T):T=>JSON.parse(JSON.stringify(value));
export const blankEvidence=():CalculationEvidence=>({note:"",sources:[],confidence:"assumed"});
export const fromCalculation=(input?:CalculationInput):CalculationForm=>{
  const dimension=(value?:Dimension):DimensionForm=>({mm:value?String(value.mm):"",evidence:value?copy(value.evidence):blankEvidence()});
  const model=input?.kind==="included"?input.model:undefined;
  return {kind:input?.kind??"included",reason:input?.kind==="excluded"?input.reason:"",model:{width:dimension(model?.width),length:dimension(model?.length),thickness:dimension(model?.thickness),deductions:model?.deductions.map(d=>({...copy(d),x_mm:String(d.x_mm),y_mm:String(d.y_mm),width_mm:String(d.width_mm),length_mm:String(d.length_mm)}))??[]}};
};
export function calculationInput(form:CalculationForm):CalculationInput|null {
  if(form.kind==="excluded")return form.reason.trim()?{kind:"excluded",reason:form.reason}:null;
  const mm=(s:string,zero=false)=>/^\d+$/.test(s)&&Number(s)>=(zero?0:1)&&Number(s)<=1000000?Number(s):NaN;
  const dimension=(d:DimensionForm):Dimension=>({mm:mm(d.mm),evidence:copy(d.evidence)});
  const model:Slab={width:dimension(form.model.width),length:dimension(form.model.length),thickness:dimension(form.model.thickness),deductions:form.model.deductions.map(d=>({...copy(d),x_mm:mm(d.x_mm,true),y_mm:mm(d.y_mm,true),width_mm:mm(d.width_mm),length_mm:mm(d.length_mm)}))};
  if([model.width,model.length,model.thickness].some(d=>!Number.isFinite(d.mm)||!d.evidence.note.trim())||model.deductions.some(d=>![d.x_mm,d.y_mm,d.width_mm,d.length_mm].every(Number.isFinite)||!d.id.trim()||!d.counterpart_item_id||!d.evidence.note.trim()))return null;
  return {kind:"included",model};
}
// JSON/KDLのキー順に依存せず、入力の値だけを比較する。
const canonical=(value:unknown):unknown=>Array.isArray(value)?value.map(canonical):value&&typeof value==="object"?Object.fromEntries(Object.entries(value).sort(([a],[b])=>a.localeCompare(b)).map(([k,v])=>[k,canonical(v)])):value;
export const sameCalculation=(a:unknown,b:unknown)=>JSON.stringify(canonical(a))===JSON.stringify(canonical(b));
export const calculationStale=(r?:CalculationReview)=>!!r&&(r.draft_changed||r.strategy_changed||r.upstream_changed||r.target_changed||r.missing_item_ids.length>0||r.invalid_sources||r.basis_unconfirmed);
