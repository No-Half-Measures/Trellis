import { invoke } from "@tauri-apps/api/core";

// Hand-written until tauri-specta bindings are generated (Phase 0).
export interface HeadInfo {
  branch: string | null;
  oid: string | null;
  summary: string | null;
}

export interface RepoSummary {
  gitDir: string;
  workdir: string | null;
  head: HeadInfo;
}

export const gitInfo = () => invoke<{ version: string }>("git_info");
export const openRepo = (path: string) => invoke<RepoSummary>("open_repo", { path });
