export interface Atlas { id: string; name: string; displayName?: string | null; path: string }
export interface CreoState {
  project_id: string;
  pending?: string;
  connected: boolean;
  atlases: Atlas[];
  selected: Atlas | null;
  error?: string | null;
  case_error?: string | null;
}
export function emptyCreo(project_id: string): CreoState {
  return {project_id, connected:false, atlases:[], selected:null};
}
export function receiveCreo(state: CreoState, reply: unknown): CreoState {
  if (!reply || typeof reply!=="object") return state;
  const r=reply as Partial<CreoState> & {request_id?:string};
  if (!state.pending || r.request_id!==state.pending || r.project_id!==state.project_id) return state;
  const connected=r.connected===true && !r.error && Array.isArray(r.atlases);
  return {...state,pending:undefined,connected,atlases:connected ? r.atlases! : [],
    selected:r.selected===undefined ? state.selected : r.selected,error:r.error,case_error:r.case_error};
}
