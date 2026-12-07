import type { Calculation } from "./calculation";
import type { ConfirmationState, Version } from "./confirmations";
import type { ItemView } from "./estimate";
export interface PriceBasis {kind:"default"|"historical"|"supplier"|"manual";confidence:"assumed"|"placeholder"|"confirmed";source:string;version:string;scope:string;region:string;quoted_on?:string|null;valid_until?:string|null;spec?:string;original_quantity?:number|null}
export interface Price {unit_price:number;base_price:number|null;basis:PriceBasis}
export type Method={kind:"material"}|{kind:"placement";material_item_id:string}|{kind:"fixed"}|{kind:"rate";target_ids:string[];basis_points:number|null;basis:PriceBasis|null};
export interface CostNode {item_id:string;scope:string;method:Method;price:Price|null}
export interface CostModel {calculation_id:string;nodes:CostNode[];unrelated:{item_id:string;reason:string}[]}
export interface CostDraft {currency:string;rule_version:number;rounding:string;revision:number;saved_revision:number;content:CostModel}
export interface RowValues {quantity:number;quantity_decimal:string|null;unit_price:number;base_price:number|null;price_basis:PriceBasis|null;amount:number}
export interface Correction {item_id:string;price:Price}
export interface CostPreview {session_revision:number;draft_revision:number;result_id:string;result_revision:number;correction:Correction|null;rows:{item_id:string;before:RowValues;after:RowValues}[];before_total:number;after_total:number;difference:number;digest:string}
export interface Costing {id:string;draft:CostDraft;adopted:{id:string;revision:number;saved_revision:number;draft:CostDraft;result:NonNullable<Calculation["result"]>;preview:CostPreview;retained_exact?:Record<string,{adoption_id:string;values:RowValues}>}|null}
export interface CostReview {adopted:boolean;needs_review:boolean;can_adopt:boolean;problems:string[]}
export interface PreviewState {target:ConfirmationState["target"];current:Version;preview:CostPreview}
export interface CostRequest {target:ConfirmationState["target"];expected:Version;operation_id:string;intent:{kind:"costing.save"|"costing.adopt"|"costing.reprice";reason:string;data:unknown}}
export interface CostRowForm {item_id:string;kind:""|"unrelated"|Method["kind"];scope:string;reason:string;unit_price:string;base_price:string;basis:PriceBasis;material_item_id:string;target_ids:string[];percent:string}
export interface CostForm {calculation_id:string;rows:CostRowForm[]}
export const blankBasis=():PriceBasis=>({kind:"manual",confidence:"assumed",source:"",version:"",scope:"",region:""});
export function costForm(items:ItemView[],model?:CostModel):CostForm {
 return {calculation_id:model?.calculation_id??"",rows:items.map(i=>{
  const n=model?.nodes.find(n=>n.item_id===i.id);const r=model?.unrelated.find(r=>r.item_id===i.id);
  const rate=n?.method.kind==="rate"?n.method:null;
  return {item_id:i.id,kind:n?.method.kind??(r?"unrelated":""),scope:n?.scope??"",reason:r?.reason??"",unit_price:n?.price?String(n.price.unit_price):"",base_price:n?.price?.base_price!=null?String(n.price.base_price):"",basis:JSON.parse(JSON.stringify(rate?.basis??n?.price?.basis??blankBasis())),material_item_id:n?.method.kind==="placement"?n.method.material_item_id:"",target_ids:rate?.target_ids??[],percent:rate?.basis_points!=null?String(rate.basis_points/100):""};
 })};
}
const integer=(s:string)=>/^\d+$/.test(s)&&Number.isSafeInteger(Number(s))&&Number(s)<=1e12?Number(s):null;
export function rowPrice(r:CostRowForm):Price|null {
 const p=integer(r.unit_price),b=r.base_price===""?null:integer(r.base_price);
 if(p==null||(r.base_price!==""&&b==null)||!r.scope.trim()||!r.basis.source.trim()||!r.basis.version.trim())return null;
 return {unit_price:p,base_price:b,basis:{...r.basis,scope:r.scope}};
}
export function costModel(f:CostForm):CostModel|null {
 if(!f.calculation_id)return null;
 const nodes:CostNode[]=[],unrelated:CostModel["unrelated"]=[];
 for(const r of f.rows) {
  if(!r.kind)continue;
  if(r.kind==="unrelated"){if(!r.reason.trim())return null;unrelated.push({item_id:r.item_id,reason:r.reason});continue;}
  if(!r.scope.trim())return null;
  let method:Method;
  if(r.kind==="rate"){
   const bp=/^\d+(\.\d{1,2})?$/.test(r.percent)?Math.round(Number(r.percent)*100):null;
   if(!r.target_ids.length||bp===null||bp>10000||!r.basis.source.trim()||!r.basis.version.trim())return null;
   method={kind:"rate",target_ids:[...r.target_ids],basis_points:bp,basis:{...r.basis,scope:r.scope}};
  }else if(r.kind==="placement"){if(!r.material_item_id)return null;method={kind:"placement",material_item_id:r.material_item_id};}
  else method={kind:r.kind};
  const price=r.kind==="rate"?null:rowPrice(r);if(r.kind!=="rate"&&!price)return null;
  nodes.push({item_id:r.item_id,scope:r.scope,method,price});
 }
 return {calculation_id:f.calculation_id,nodes,unrelated};
}
