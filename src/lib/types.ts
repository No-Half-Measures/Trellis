import type * as B from "../bindings";

// Commands return the `_Serialize` shapes; re-export them under plain names.
export type { Blame, BlobContent, FileDiff, GraphRow, RecentRepo, RefLabel } from "../bindings";
export type OpenedRepo = B.OpenedRepo_Serialize;
export type RefList = B.RefList_Serialize;
export type BranchRef = B.BranchRef;
export type StashRef = B.StashRef;
export type GraphSummary = B.GraphSummary_Serialize;
export type GraphOptions = B.GraphOptions_Serialize;
export type CommitDetails = B.CommitDetails_Serialize;
export type FileChange = B.FileChange_Serialize;
export type FileHistoryEntry = B.FileHistoryEntry_Serialize;
export type Progress = B.Progress_Deserialize;
