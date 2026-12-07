import type { Answer, ConfirmationState } from "./confirmations";
import type { SourceRefView } from "./estimate";
export type PremiseScope = {kind:"unspecified"}|{kind:"session"}|{kind:"items";ids:string[]};
export type PremiseStatus = "condition"|"provisional"|"on_hold";
export interface PremiseContent {
  title:string;statement:string;application:string;scope:PremiseScope;status:PremiseStatus;
  evidence:string;confirmation_ids:string[];sources:SourceRefView[];
}
export interface Premise {
  id:string;draft:PremiseContent;
  adopted:null|{content:PremiseContent;revision:number;answers:{id:string;question:string;answer:Answer}[];
    documents:{source:SourceRefView;filename:string;sha256:string;size:number}[]};
  review_item_ids:string[];review_scope_unknown?:boolean;
}
export interface PremiseReview {
  premise_id:string;draft_changed:boolean;review_item_ids:string[];missing_item_ids:string[];
  scope_unknown:boolean;changed_confirmation_ids:string[];changed_document_ids:string[];
}
export interface PremiseRequest {
  target:ConfirmationState["target"];expected:ConfirmationState["current"];operation_id:string;
  intent:{kind:"premise.save"|"premise.adopt";reason:string;data:{id:string;draft?:PremiseContent}};
}
export const premiseLabels:Record<PremiseStatus,string>={condition:"通常条件",provisional:"仮条件",on_hold:"保留"};
export const emptyPremise = ():PremiseContent=>({title:"",statement:"",application:"",scope:{kind:"unspecified"},status:"provisional",evidence:"",confirmation_ids:[],sources:[]});
