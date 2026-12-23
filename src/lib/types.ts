import type { Channel } from "@tauri-apps/api/core";
import type * as B from "../bindings";

// Commands return the `_Serialize` shapes; re-export them under plain names.
export type {
  AiTool,
  Blame,
  BlobContent,
  CommitLine,
  FileDiff,
  GraphRow,
  HistoryEdit,
  HistoryPlan,
  RecentRepo,
  RefLabel,
} from "../bindings";
export type CoAuthor = B.CoAuthor_Serialize;
export type OpenedRepo = B.OpenedRepo_Serialize;
export type RefList = B.RefList_Serialize;
export type BranchRef = B.BranchRef;
export type StashRef = B.StashRef;
export type GraphSummary = B.GraphSummary_Serialize;
export type GraphOptions = B.GraphOptions_Serialize;
export type CommitDetails = B.CommitDetails_Serialize;
export type CommitStats = B.CommitStats_Serialize;
export type Comparison = B.Comparison_Serialize;
export type FileStat = B.FileStat_Serialize;
export type FileChange = B.FileChange_Serialize;
export type FileHistoryEntry = B.FileHistoryEntry_Serialize;
export type Progress = B.Progress_Deserialize;
export type WorkingStatus = B.WorkingStatus_Serialize;
export type StatusFile = B.StatusFile_Serialize;
export type WorkingDiff = B.WorkingDiff_Serialize;
export type WorkingTexts = B.WorkingTexts;
export type Hunk = B.Hunk_Serialize;
export type DiffLine = B.DiffLine_Serialize;
export type HunkSelection = B.HunkSelection_Deserialize;
export type { CommitResult, DiffSide, LineAction, RepoChanged, StashAction } from "../bindings";

export interface RunOptions<T> {
  /** The operation moves refs, so the graph and branch list reload. */
  refs?: boolean;
  /** Toast shown on success. */
  success?: (
    result: T,
  ) => string | { text: string; detail?: string; action?: { label: string; onClick: () => void } };
}

/** Runs a repository write, reporting failures as toasts and refreshing afterwards. */
export type Run = <T>(
  label: string,
  fn: () => Promise<T>,
  opts?: RunOptions<T>,
) => Promise<T | undefined>;
export type OpState = B.OpState_Serialize;
export type UndoState = B.UndoState_Serialize;
export type ConflictFile = B.ConflictFile_Serialize;
export type {
  MergeChunk,
  MergeMode,
  OpControl,
  OpKind,
  OpOutcome,
  PullMode,
  ResetMode,
  Resolution,
} from "../bindings";
export type LfsInfo = B.LfsInfo_Serialize;
export type LfsLock = B.LfsLock_Serialize;
export type { LfsFile } from "../bindings";
export type Preferences = B.Preferences_Serialize;
export type HostedRepo = B.HostedRepo_Serialize;
export type {
  Account,
  AppInfo,
  AvailableUpdate,
  CommitState,
  CommitStatus,
  DeviceCode,
  Provider,
  PullRequest,
} from "../bindings";
export type Submodule = B.Submodule_Serialize;
export type SubmoduleChange = B.SubmoduleChange_Serialize;
export type Worktree = B.Worktree_Serialize;
export type Profile = B.Profile_Serialize;
export type RepoProfile = B.RepoProfile_Serialize;
export type { SigningFormat } from "../bindings";
export type Remote = B.Remote_Serialize;
export type PushOptions = B.PushOptions_Deserialize;

/** Runs a cancellable network operation with a progress panel; otherwise like `Run`. */
export type RunNetwork = <T>(
  label: string,
  fn: (opId: number, onProgress: Channel<Progress>) => Promise<T>,
  opts?: RunOptions<T>,
) => Promise<T | undefined>;
