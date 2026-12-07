import type { Premise } from "./premises";
import type { SavedStrategy } from "./strategy";
import type { ItemView } from "./estimate";
import type { Confirmation, ConfirmationState } from "./confirmations";
export interface SavedSource {revision:number;sha256:string;size:number}
export interface ReviewInput {name:string;reviewer:string;scope:string;comment:string;acknowledged_unresolved:boolean}
export interface ReviewIssue {kind:string;id:string;item_ids:string[];message:string}
export interface ReviewDocument {id:string;filename:string;source_path:string|null;sha256:string|null;size:number|null}
export interface ReviewRow {item:Omit<ItemView,"amount">;amount:number;quantity_status:string;quantity_basis:string;inclusion:string;amount_basis:string}
export interface ReviewSummary {revision:number;total:number;rows:ReviewRow[];documents:ReviewDocument[];issues:ReviewIssue[];confirmations:Confirmation[];premises:Premise[];strategy:SavedStrategy|null}
export interface ReviewVersion {id:string;input:ReviewInput;created_at:string;recorded_revision:number;source:SavedSource;summary:ReviewSummary}
export interface ReviewState extends ConfirmationState {summary:ReviewSummary;versions:ReviewVersion[];history:{source:SavedSource;total:number}[]}
export interface ReviewPreview extends ConfirmationState {source:SavedSource;input:ReviewInput;summary:ReviewSummary;digest:string}
export interface RestorePreview extends ConfirmationState {source:SavedSource;before:ReviewSummary;after:ReviewSummary;difference:number;restored_fields:string[];retained_fields:string[];changed_fields:string[];digest:string}
export interface VersionState extends ConfirmationState {version:ReviewVersion}
export type ReviewQuery={kind:"current"}|{kind:"preview";input:ReviewInput}|{kind:"version";version_id:string}|{kind:"restore_preview";source:SavedSource};
export interface ReviewRequest {target:ConfirmationState["target"];expected:ConfirmationState["current"];operation_id:string;intent:{kind:"review.create"|"review.restore";reason:string;data:Record<string,unknown>}}
export const quantityStatus:Record<string,string>={adopted:"採用済み",retained_adoption:"過去の採用値を保持",candidate:"未採用の試算候補",uncalculated:"結果未算定",excluded:"計算の対象外",unrecorded:"計算・採用は未記録"};
