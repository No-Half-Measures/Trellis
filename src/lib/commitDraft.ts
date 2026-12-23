import { pathKey } from "./format";

interface CommitDraft {
  summary: string;
  body: string;
  amend: boolean;
  signoff: boolean;
  loaded: string | null;
  amendHead: string | null;
}

export const emptyDraft: CommitDraft = {
  summary: "",
  body: "",
  amend: false,
  signoff: false,
  loaded: null,
  amendHead: null,
};

const draftKey = (root: string) => "commitDraft:" + pathKey(root);

export function loadDraft(root: string): CommitDraft {
  try {
    const raw = localStorage.getItem(draftKey(root));
    if (!raw) return emptyDraft;
    const { summary, body, amend, signoff, loaded, amendHead } = JSON.parse(raw);
    if (
      typeof summary !== "string" ||
      typeof body !== "string" ||
      typeof amend !== "boolean" ||
      typeof signoff !== "boolean" ||
      (loaded !== null && typeof loaded !== "string") ||
      (amendHead !== null && typeof amendHead !== "string")
    )
      return emptyDraft;
    return { summary, body, amend, signoff, loaded, amendHead };
  } catch {
    return emptyDraft;
  }
}

export function saveDraft(root: string, draft: CommitDraft) {
  try {
    const key = draftKey(root);
    if (draft.summary.trim() || draft.body.trim()) localStorage.setItem(key, JSON.stringify(draft));
    else localStorage.removeItem(key);
  } catch {
    // Editing still works without storage.
  }
}
