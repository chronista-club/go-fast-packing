import type { Confirmation, ConfirmationState } from "./confirmations";
import type { Premise, PremiseReview } from "./premises";
export interface StrategyContent {summary:string;work_order:string[];hold_policy:string}
export interface StrategyBasis {
  documents:{id:string;filename:string;source_path:string|null;sha256:string|null;size:number|null}[];
  reading_status:"unrecorded";premises:Premise[];confirmations:Confirmation[];premise_reviews:PremiseReview[];
  items:{id:string;name:string}[];
}
export interface StrategyDraft {content:StrategyContent;source_revision:number;saved_revision:number;basis:StrategyBasis}
export interface SavedStrategy {draft:StrategyDraft;confirmed:{draft:StrategyDraft;revision:number}|null}
export interface StrategyDifference {documents_changed:boolean;premises_changed:boolean;confirmations_changed:boolean;items_changed:boolean;unknown_document_ids:string[]}
export interface StrategyReview {draft:StrategyDifference;confirmed:StrategyDifference|null;draft_changed:boolean}
export interface StrategyRequest {
  target:ConfirmationState["target"];expected:ConfirmationState["current"];operation_id:string;
  intent:{kind:"strategy.save"|"strategy.confirm";reason:string;data:{content?:StrategyContent}};
}
export const strategyChanged=(diff:StrategyDifference|undefined|null)=>!!diff&&(diff.documents_changed||diff.premises_changed||diff.confirmations_changed||diff.items_changed);
