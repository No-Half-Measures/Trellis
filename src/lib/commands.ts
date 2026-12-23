interface CommandInfo {
  group: string;
  label: string;
  /** Default shortcuts. */
  keys: string[];
}

const command = (group: string, label: string, ...keys: string[]): CommandInfo => ({
  group,
  label,
  keys,
});

/** Every command that can have a shortcut, in the order the palette lists them. */
export const COMMANDS = {
  "app.palette": command("Trellis", "Show command palette", "Ctrl+Shift+P"),
  "app.settings": command("Trellis", "Settings…", "Ctrl+,"),
  "app.accounts": command("Trellis", "Hosting accounts (GitHub, GitLab)…"),
  "repo.undo": command("Repository", "Undo last action", "Ctrl+Z"),
  "repo.redo": command("Repository", "Redo last undone action", "Ctrl+Y", "Ctrl+Shift+Z"),
  "repo.compare": command("Repository", "Compare commits or branches…"),
  "repo.refresh": command("Repository", "Refresh", "F5"),
  "repo.search": command("Repository", "Search commits", "Ctrl+F"),
  "repo.fetch": command("Remote", "Fetch all remotes", "Ctrl+Shift+F"),
  "repo.pull": command("Remote", "Pull current branch", "Ctrl+Shift+L"),
  "repo.push": command("Remote", "Push current branch", "Ctrl+Shift+K"),
  "repo.pushTo": command("Remote", "Push current branch to…"),
  "repo.createPull": command("Remote", "Create pull request from current branch…"),
  "repo.addRemote": command("Remote", "Add remote…"),
  "submodule.add": command("Submodule", "Add submodule…"),
  "submodule.update": command("Submodule", "Update all submodules"),
  "lfs.manage": command("Repository", "Git LFS: patterns, files and locks…"),
  "changes.show": command("Changes", "Show uncommitted changes", "Ctrl+Shift+G"),
  "changes.stageAll": command("Changes", "Stage all", "Ctrl+Shift+A"),
  "changes.unstageAll": command("Changes", "Unstage all", "Ctrl+Shift+U"),
  "changes.discardAll": command("Changes", "Discard all unstaged changes"),
  "changes.commit": command("Changes", "Commit staged changes", "Ctrl+Enter"),
  "changes.amend": command("Changes", "Amend previous commit (on or off)"),
  "changes.stash": command("Changes", "Stash all changes", "Ctrl+Shift+S"),
  "changes.stashNamed": command("Changes", "Stash with a message…"),
  "changes.pop": command("Changes", "Pop newest stash"),
  "branch.create": command("Branch", "Create branch at HEAD…", "Ctrl+B"),
  "branch.tag": command("Branch", "Create tag at HEAD…"),
  "branch.worktree": command("Branch", "Create worktree at HEAD…"),
  "branch.rename": command("Branch", "Rename current branch…"),
  "branch.upstream": command("Branch", "Set upstream of current branch…"),
  "commit.checkout": command("Selected commit", "Check out (detached)"),
  "commit.branch": command("Selected commit", "Create branch here…"),
  "commit.tag": command("Selected commit", "Create tag here…"),
  "commit.worktree": command("Selected commit", "Create worktree here…"),
  "commit.rebase": command("Selected commit", "Rebase current branch onto it…"),
  "commit.rebaseInteractive": command(
    "Selected commit",
    "Interactively rebase current branch onto it…",
  ),
  "commit.cherryPick": command("Selected commit", "Cherry-pick"),
  "commit.revert": command("Selected commit", "Revert"),
  "commit.reset": command("Selected commit", "Reset current branch to it…"),
  "commit.reword": command("Selected commit", "Edit message…"),
  "commit.squash": command("Selected commit", "Squash into parent…"),
  "commit.fixup": command("Selected commit", "Add staged changes to it"),
  "commit.drop": command("Selected commit", "Drop…"),
  "commit.compareHead": command("Selected commit", "Compare with HEAD"),
  "commit.compareWorktree": command("Selected commit", "Compare with working tree"),
  "commit.copy": command("Selected commit", "Copy SHA"),
  "op.continue": command("Operation", "Continue merge, rebase, cherry-pick or revert"),
  "op.skip": command("Operation", "Skip this commit"),
  "op.abort": command("Operation", "Abort…"),
  "view.fileTree": command("View", "Show changed files as a tree or a list"),
  "view.terminal": command("View", "Show or hide terminal", "Ctrl+`"),
  "view.remotes": command("View", "Show or hide remote branches"),
  "view.tags": command("View", "Show or hide tags"),
  "view.stashes": command("View", "Show or hide stashes"),
  "view.reset": command("View", "Show all branches again"),
  "profile.manage": command("Profile", "Manage profiles…"),
  "profile.write": command("Profile", "Write profile to repository config…"),
  "app.open": command("Trellis", "Open repository…", "Ctrl+O"),
  "app.newTab": command("Trellis", "New tab (open, clone or create)", "Ctrl+T"),
  "app.closeTab": command("Trellis", "Close tab", "Ctrl+W"),
  "app.nextTab": command("Trellis", "Next tab", "Ctrl+Tab"),
  "app.previousTab": command("Trellis", "Previous tab", "Ctrl+Shift+Tab"),
  "app.moveTabLeft": command("Trellis", "Move tab left", "Ctrl+Shift+PageUp"),
  "app.moveTabRight": command("Trellis", "Move tab right", "Ctrl+Shift+PageDown"),
  "app.shortcuts": command("Trellis", "Keyboard shortcuts…"),
} satisfies Record<string, CommandInfo>;

export type CommandId = keyof typeof COMMANDS;
export const COMMAND_IDS = Object.keys(COMMANDS) as CommandId[];
