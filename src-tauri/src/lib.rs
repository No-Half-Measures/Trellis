mod accounts;
mod editor;
mod error;
pub mod helper;
mod settings;
mod updates;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use accounts::Account;
use error::IpcError;
use git_core::{
    Blame, BlobContent, Cancel, CheckoutTarget, CommitDetails, CommitLine, CommitOptions,
    CommitResult, CommitStats, Comparison, ConflictFile, DiffSide, FileDiff, FileHistoryEntry, Git,
    GraphOptions, GraphRow, GraphSummary, HistoryEdit, HistoryPlan, HunkSelection, LfsInfo,
    LfsLock, LineAction, MergeMode, OpControl, OpOutcome, OpState, Progress, PullMode,
    PullRequestRef, PushOptions, RefList, Remote, RepoSummary, RepoWatcher, ResetMode, Resolution,
    Session, StashAction, StashOptions, StatusFile, Submodule, UndoState, WorkingDiff,
    WorkingStatus, WorkingTexts, Worktree, WorktreeTarget,
};
use helper::{AskpassPrompt, EditRequest, HelperClosed, HelperEvent, HelperServer};
use hosting::{
    Client, CommitStatus, DeviceCode, NewPullRequest, Provider, PullRequest, RemoteRepo,
};
use serde::Serialize;
use settings::{OpenTabs, Preferences, Profile, RecentRepo, Settings, ThemeChoice};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};
use tauri_specta::{Builder, Event, collect_commands, collect_events};

/// Most rows a single `graph_rows` call returns.
const MAX_PAGE: u32 = 1000;

struct OpenRepo {
    session: Arc<Session>,
    /// Stops watching when the repository is closed.
    _watcher: Option<RepoWatcher>,
}

struct AppState {
    git: Result<Git, String>,
    sessions: Mutex<HashMap<u32, OpenRepo>>,
    next_id: AtomicU32,
    settings: Settings,
    /// Cancel tokens of running network operations, by frontend-chosen id.
    ops: Mutex<HashMap<u32, Cancel>>,
    helper: Arc<HelperServer>,
    terminals: Mutex<HashMap<u32, pty::Terminal>>,
}

/// Runs the helper if git started this process as one; see [`helper`].
pub fn git_helper() -> Option<i32> {
    helper::helper_main()
}

/// Registers a cancellable operation and removes it again when dropped.
struct OpGuard<'a> {
    state: &'a AppState,
    id: u32,
    cancel: Cancel,
}

impl<'a> OpGuard<'a> {
    fn new(state: &'a AppState, id: u32, quiet: bool) -> Self {
        let cancel = if quiet {
            Cancel::quiet()
        } else {
            Cancel::default()
        };
        state
            .ops
            .lock()
            .expect("ops lock")
            .insert(id, cancel.clone());
        Self { state, id, cancel }
    }
}

impl Drop for OpGuard<'_> {
    fn drop(&mut self) {
        self.state.ops.lock().expect("ops lock").remove(&self.id);
    }
}

impl AppState {
    fn git(&self) -> Result<Git, IpcError> {
        self.git.clone().map_err(IpcError::git_unavailable)
    }

    fn session(&self, id: u32) -> Result<Arc<Session>, IpcError> {
        self.sessions
            .lock()
            .expect("sessions lock")
            .get(&id)
            .map(|r| r.session.clone())
            .ok_or_else(|| IpcError::internal(format!("no open repository with id {id}")))
    }

    /// Gives every open repository its profile's current identity.
    fn apply_profiles(&self) {
        for repo in self.sessions.lock().expect("sessions lock").values() {
            let profile = self.settings.repo_profile(repo.session.dir());
            repo.session.set_identity(profile.map(|p| p.identity));
        }
    }

    /// Finds the hosted repository that `session`'s pull requests go to: the
    /// `upstream` remote (by convention the original of a fork), else
    /// `origin`, else any other on a known server.
    fn hosted(
        &self,
        session: &Session,
    ) -> Result<Option<(HostedRepo, RemoteRepo, Option<Account>)>, IpcError> {
        let mut remotes = session.remotes()?;
        remotes.sort_by_key(|r| match r.name.as_str() {
            "upstream" => 0,
            "origin" => 1,
            _ => 2,
        });
        Ok(remotes.into_iter().find_map(|r| {
            let repo = hosting::parse_remote(r.fetch_url.as_deref()?)?;
            let account = self.settings.account_for(session.dir(), &repo);
            let provider = match (&account, repo.host.as_str()) {
                (Some(a), _) => a.provider,
                (None, "github.com") => Provider::GitHub,
                (None, "gitlab.com") => Provider::GitLab,
                _ => return None,
            };
            let hosted = HostedRepo {
                remote: r.name,
                provider,
                host: repo.host.clone(),
                path: repo.path.clone(),
                account: account.as_ref().map(|a| a.id.clone()),
            };
            Some((hosted, repo, account))
        }))
    }

    /// An API client for `session`'s hosted repository, and its path there.
    fn hosting_client(&self, session: &Session) -> Result<(Client, Account, String), IpcError> {
        match self.hosted(session)? {
            Some((_, repo, Some(account))) => Ok((accounts::client(&account)?, account, repo.path)),
            _ => Err(IpcError::internal(
                "No signed-in hosting account matches this repository's remotes.",
            )),
        }
    }

    /// Refuses to delete `folder` while a tab has it or a folder in it open:
    /// the tab's watcher and terminal would make Windows delete only part.
    fn ensure_not_open(&self, folder: &Path) -> Result<(), IpcError> {
        let key = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
        let folder = key(folder);
        let sessions = self.sessions.lock().expect("sessions lock");
        if sessions
            .values()
            .any(|r| key(r.session.dir()).starts_with(&folder))
        {
            return Err(
                git_core::Error::Refused("Close its tab first, then remove it.".into()).into(),
            );
        }
        Ok(())
    }

    fn open(&self, app: &AppHandle, path: &Path) -> Result<OpenedRepo, IpcError> {
        let (session, summary) = Session::open(self.git()?, path)?;
        let root = session.dir().to_owned();
        session.set_identity(self.settings.repo_profile(&root).map(|p| p.identity));
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let app = app.clone();
        // Without a watcher the app still works; the user refreshes with F5.
        let watcher = session
            .watch(move |change| {
                let _ = RepoChanged {
                    session_id: id,
                    refs: change.refs,
                    worktree: change.worktree,
                }
                .emit(&app);
            })
            .ok();
        let repo = OpenRepo {
            session: Arc::new(session),
            _watcher: watcher,
        };
        self.sessions
            .lock()
            .expect("sessions lock")
            .insert(id, repo);
        self.settings.add_recent(&root);
        Ok(OpenedRepo {
            session_id: id,
            name: root.file_name().map_or_else(
                || root.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            ),
            path: root,
            summary,
        })
    }
}

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct GitInfo {
    version: String,
}

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct OpenedRepo {
    session_id: u32,
    name: String,
    path: PathBuf,
    summary: RepoSummary,
}

/// Where a repository is hosted.
#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct HostedRepo {
    /// The remote that pull requests go to.
    remote: String,
    provider: Provider,
    host: String,
    path: String,
    /// Id of the account to use; `None` when not signed in to the host.
    account: Option<String>,
}

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct RepoProfile {
    /// The profile chosen for this repository.
    profile: Option<Profile>,
    /// The `Name <email>` new commits get, from the profile or git's config.
    identity: Option<String>,
}

/// Something outside the app (or a write by it) changed the repository.
#[derive(Clone, Serialize, specta::Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
struct RepoChanged {
    session_id: u32,
    /// Refs, HEAD or stashes moved: reload refs and the graph.
    refs: bool,
    /// The working tree or index changed: reload status.
    worktree: bool,
}

/// Runs blocking git work off the async runtime's worker threads.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, IpcError> + Send + 'static,
) -> Result<T, IpcError> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| IpcError::internal(e.to_string()))?
}

type State<'a> = tauri::State<'a, AppState>;

#[tauri::command]
#[specta::specta]
fn git_info(state: State<'_>) -> Result<GitInfo, IpcError> {
    Ok(GitInfo {
        version: state.git()?.version().to_string(),
    })
}

#[tauri::command]
#[specta::specta]
fn preferences(state: State<'_>) -> Preferences {
    state.settings.preferences()
}

#[tauri::command]
#[specta::specta]
fn save_preferences(
    app: tauri::AppHandle,
    state: State<'_>,
    preferences: Preferences,
) -> Result<(), IpcError> {
    apply_appearance(&app, &preferences);
    Ok(state.settings.save_preferences(preferences)?)
}

/// The web view reports the theme to the page as `prefers-color-scheme`.
fn apply_appearance(app: &tauri::AppHandle, preferences: &Preferences) {
    app.set_theme(match preferences.theme {
        ThemeChoice::System => None,
        ThemeChoice::Light => Some(tauri::Theme::Light),
        ThemeChoice::Dark => Some(tauri::Theme::Dark),
    });
    for window in app.webview_windows().values() {
        // Out of range, the settings could not be reached to change it back.
        let _ = window.set_zoom(f64::from(preferences.zoom.clamp(50, 200)) / 100.0);
    }
}

/// Repository paths given on the command line, e.g. `trellis C:/src/repo`.
#[tauri::command]
#[specta::specta]
fn startup_paths() -> Vec<PathBuf> {
    std::env::args_os().skip(1).map(PathBuf::from).collect()
}

#[tauri::command]
#[specta::specta]
fn open_tabs(state: State<'_>) -> OpenTabs {
    state.settings.open_tabs()
}

#[tauri::command]
#[specta::specta]
fn save_open_tabs(state: State<'_>, tabs: OpenTabs) {
    state.settings.save_open_tabs(tabs);
}

#[tauri::command]
#[specta::specta]
fn recent_repos(state: State<'_>) -> Vec<RecentRepo> {
    state.settings.recent()
}

#[tauri::command]
#[specta::specta]
fn remove_recent_repo(state: State<'_>, path: PathBuf) {
    state.settings.remove_recent(&path);
}

#[tauri::command]
#[specta::specta]
fn profiles(state: State<'_>) -> Vec<Profile> {
    state.settings.profiles()
}

#[tauri::command]
#[specta::specta]
fn save_profile(state: State<'_>, profile: Profile) -> Result<(), IpcError> {
    let saved = state.settings.save_profile(profile);
    state.apply_profiles();
    Ok(saved?)
}

#[tauri::command]
#[specta::specta]
fn delete_profile(state: State<'_>, id: String) -> Result<(), IpcError> {
    let saved = state.settings.delete_profile(&id);
    state.apply_profiles();
    Ok(saved?)
}

#[tauri::command]
#[specta::specta]
fn accounts(state: State<'_>) -> Vec<Account> {
    state.settings.accounts()
}

/// The providers whose public server this build can sign in to in the browser.
#[tauri::command]
#[specta::specta]
fn browser_sign_in_providers() -> Vec<Provider> {
    [Provider::GitHub, Provider::GitLab]
        .into_iter()
        .filter(|p| hosting::client_id(*p).is_some())
        .collect()
}

/// Signs in to `server` with a personal access token.
#[tauri::command]
#[specta::specta]
async fn sign_in_with_token(
    app: tauri::AppHandle,
    provider: Provider,
    server: String,
    token: String,
) -> Result<Account, IpcError> {
    blocking(move || {
        let token = hosting::Token::personal(token.trim().to_owned());
        let account = accounts::sign_in(provider, hosting::server_url(&server)?, &token)?;
        let state = app.state::<AppState>();
        state.settings.save_account(account.clone())?;
        Ok(account)
    })
    .await
}

/// Signs in to github.com or gitlab.com. `on_code` gets the code the user
/// has to enter in the browser.
#[tauri::command]
#[specta::specta]
async fn sign_in_with_browser(
    app: tauri::AppHandle,
    op_id: u32,
    provider: Provider,
    on_code: Channel<DeviceCode>,
) -> Result<Account, IpcError> {
    blocking(move || {
        let state = app.state::<AppState>();
        let op = OpGuard::new(&state, op_id, false);
        let server = match provider {
            Provider::GitHub => "https://github.com",
            Provider::GitLab => "https://gitlab.com",
        };
        let client_id = hosting::client_id(provider)
            .ok_or_else(|| IpcError::internal("This build has no OAuth app"))?;
        let token = hosting::device_login(
            provider,
            server,
            client_id,
            |code| {
                let _ = on_code.send(code);
            },
            || op.cancel.is_cancelled(),
        )?;
        let account = accounts::sign_in(provider, server.into(), &token)?;
        state.settings.save_account(account.clone())?;
        Ok(account)
    })
    .await
}

#[tauri::command]
#[specta::specta]
async fn remove_account(app: tauri::AppHandle, id: String) -> Result<(), IpcError> {
    blocking(move || {
        accounts::forget(&id)?;
        Ok(app.state::<AppState>().settings.delete_account(&id)?)
    })
    .await
}

#[tauri::command]
#[specta::specta]
async fn detected_editor() -> Result<Option<PathBuf>, IpcError> {
    blocking(|| Ok(editor::detect())).await
}

#[tauri::command]
#[specta::specta]
async fn open_in_editor(state: State<'_>, session_id: u32, path: String) -> Result<bool, IpcError> {
    let session = state.session(session_id)?;
    let chosen = state.settings.preferences().editor;
    blocking(move || {
        let file = session.working_file(&path)?;
        let Some(program) = chosen.or_else(editor::detect) else {
            return Ok(false);
        };
        editor::open(&program, &file)?;
        Ok(true)
    })
    .await
}

#[tauri::command]
#[specta::specta]
async fn show_in_explorer(state: State<'_>, session_id: u32, path: String) -> Result<(), IpcError> {
    let session = state.session(session_id)?;
    blocking(move || {
        tauri_plugin_opener::reveal_item_in_dir(session.working_file(&path)?)
            .map_err(|e| IpcError::internal(e.to_string()))
    })
    .await
}

/// Opens a web page in the default browser.
#[tauri::command]
#[specta::specta]
async fn open_web_page(url: String) -> Result<(), IpcError> {
    // Anything else could start a program.
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err(IpcError::internal(format!("not a web page: {url}")));
    }
    blocking(move || {
        tauri_plugin_opener::open_url(url, None::<&str>)
            .map_err(|e| IpcError::internal(e.to_string()))
    })
    .await
}

/// Uses profile `id` for the repository; `None` goes back to git's config.
#[tauri::command]
#[specta::specta]
fn set_repo_profile(state: State<'_>, session_id: u32, id: Option<String>) -> Result<(), IpcError> {
    let session = state.session(session_id)?;
    let saved = state.settings.set_repo_profile(session.dir(), id);
    state.apply_profiles();
    Ok(saved?)
}

#[tauri::command]
#[specta::specta]
async fn repo_profile(app: tauri::AppHandle, session_id: u32) -> Result<RepoProfile, IpcError> {
    blocking(move || {
        let state = app.state::<AppState>();
        let session = state.session(session_id)?;
        Ok(RepoProfile {
            profile: state.settings.repo_profile(session.dir()),
            identity: session.current_identity(),
        })
    })
    .await
}

#[tauri::command]
#[specta::specta]
async fn open_repo(app: tauri::AppHandle, path: PathBuf) -> Result<OpenedRepo, IpcError> {
    blocking(move || app.state::<AppState>().open(&app, &path)).await
}

#[tauri::command]
#[specta::specta]
async fn init_repo(app: tauri::AppHandle, path: PathBuf) -> Result<OpenedRepo, IpcError> {
    blocking(move || {
        let state = app.state::<AppState>();
        git_core::init_repo(&state.git()?, &path)?;
        state.open(&app, &path)
    })
    .await
}

#[tauri::command]
#[specta::specta]
async fn clone_repo(
    app: tauri::AppHandle,
    op_id: u32,
    url: String,
    dest: PathBuf,
    on_progress: Channel<Progress>,
) -> Result<OpenedRepo, IpcError> {
    blocking(move || {
        let state = app.state::<AppState>();
        let op = OpGuard::new(&state, op_id, false);
        git_core::clone_repo(&state.git()?, &url, &dest, &op.cancel, |p| {
            let _ = on_progress.send(p);
        })?;
        state.open(&app, &dest)
    })
    .await
}

/// Cancels the network operation `op_id`, if it is still running.
#[tauri::command]
#[specta::specta]
fn cancel_op(state: State<'_>, op_id: u32) {
    if let Some(cancel) = state.ops.lock().expect("ops lock").get(&op_id) {
        cancel.cancel();
    }
}

/// Answers an `AskpassPrompt` or `EditRequest`; `None` cancels it.
#[tauri::command]
#[specta::specta]
fn helper_reply(state: State<'_>, id: u32, answer: Option<String>) {
    state.helper.reply(id, answer);
}

/// Defines a cancellable command that streams progress over `on_progress`.
/// It never prompts for credentials when `quiet` is true.
macro_rules! network_command {
    ($name:ident($($arg:ident: $ty:ty),* $(,)?) -> $ret:ty, quiet: $quiet:expr, |$s:ident, $c:ident, $p:ident| $body:expr) => {
        // They are the fields of one IPC message.
        #[allow(clippy::too_many_arguments)]
        #[tauri::command]
        #[specta::specta]
        async fn $name(
            app: tauri::AppHandle,
            session_id: u32,
            op_id: u32,
            $($arg: $ty,)*
            on_progress: Channel<Progress>,
        ) -> Result<$ret, IpcError> {
            blocking(move || {
                let state = app.state::<AppState>();
                let $s = state.session(session_id)?;
                let op = OpGuard::new(&state, op_id, $quiet);
                let $c = &op.cancel;
                let $p = |p| {
                    let _ = on_progress.send(p);
                };
                Ok($body?)
            })
            .await
        }
    };
}

// `background` fetches (auto-fetch) fail instead of asking for credentials.
network_command!(
    fetch(remote: Option<String>, background: bool) -> String,
    quiet: background,
    |s, c, p| s.fetch(remote.as_deref(), c, p)
);
network_command!(pull(mode: PullMode) -> OpOutcome, quiet: false, |s, c, p| s
    .pull(mode, c, p));
network_command!(push(options: PushOptions) -> String, quiet: false, |s, c, p| s
    .push(&options, c, p));
network_command!(
    push_ref(remote: String, full_name: String, remove: bool) -> String,
    quiet: false,
    |s, c, p| s.push_ref(&remote, &full_name, remove, c, p)
);

#[tauri::command]
#[specta::specta]
fn close_repo(state: State<'_>, session_id: u32) {
    state
        .sessions
        .lock()
        .expect("sessions lock")
        .remove(&session_id);
}

/// Defines an async command that runs `$body` with the session on a blocking thread.
macro_rules! session_command {
    ($name:ident($($arg:ident: $ty:ty),* $(,)?) -> $ret:ty, |$s:ident| $body:expr) => {
        #[tauri::command]
        #[specta::specta]
        async fn $name(app: tauri::AppHandle, session_id: u32, $($arg: $ty),*) -> Result<$ret, IpcError> {
            blocking(move || {
                let $s = app.state::<AppState>().session(session_id)?;
                Ok($body?)
            })
            .await
        }
    };
}

session_command!(refs() -> RefList, |s| s.refs());
session_command!(refs_state() -> String, |s| s.refs_state());
session_command!(load_graph(options: GraphOptions) -> GraphSummary, |s| s
    .load_graph(&options));
session_command!(graph_rows(start: u32, count: u32) -> Vec<GraphRow>, |s| s
    .graph_rows(start, count.min(MAX_PAGE)));
session_command!(row_of(oid: String) -> Option<u32>, |s| s.row_of(&oid));
session_command!(search(query: String) -> Vec<u32>, |s| s.search(&query));
session_command!(commit_details(oid: String) -> CommitDetails, |s| s
    .commit_details(&oid));
session_command!(
    compare(from: String, to: Option<String>, since_split: bool) -> Comparison,
    |s| s.compare(&from, to.as_deref(), since_split)
);
session_command!(
    compare_stats(base: String, to: Option<String>) -> CommitStats,
    |s| s.compare_stats(&base, to.as_deref())
);
session_command!(
    compare_file(
        base: String,
        to: Option<String>,
        path: String,
        old_path: Option<String>,
    ) -> FileDiff,
    |s| s.compare_file(&base, to.as_deref(), &path, old_path.as_deref())
);
session_command!(commit_stats(oid: String) -> CommitStats, |s| s
    .commit_stats(&oid));
session_command!(
    file_diff(oid: String, path: String, old_path: Option<String>) -> FileDiff,
    |s| s.file_diff(&oid, &path, old_path.as_deref())
);
session_command!(file_at(oid: String, path: String) -> BlobContent, |s| s
    .file_at(&oid, &path));
session_command!(
    file_history(oid: String, path: String) -> Vec<FileHistoryEntry>,
    |s| s.file_history(&oid, &path)
);
session_command!(blame(oid: String, path: String) -> Blame, |s| s
    .blame(&oid, &path));

session_command!(status() -> WorkingStatus, |s| s.status());
session_command!(
    working_diff(side: DiffSide, path: String, old_path: Option<String>) -> WorkingDiff,
    |s| s.working_diff(side, &path, old_path.as_deref())
);
session_command!(
    working_texts(side: DiffSide, path: String, old_path: Option<String>) -> Option<WorkingTexts>,
    |s| s.working_texts(side, &path, old_path.as_deref())
);
session_command!(
    apply_lines(
        path: String,
        old_path: Option<String>,
        action: LineAction,
        selection: Vec<HunkSelection>,
        diff_id: String,
    ) -> (),
    |s| s.apply_lines(&path, old_path.as_deref(), action, &selection, &diff_id)
);
session_command!(stage_files(paths: Vec<String>) -> (), |s| s.stage(&paths));
session_command!(unstage_files(paths: Vec<String>) -> (), |s| s
    .unstage(&paths));
session_command!(discard_files(files: Vec<StatusFile>) -> (), |s| s
    .discard(&files));
session_command!(ignore_path(pattern: String) -> (), |s| s.ignore(&pattern));
session_command!(
    create_commit(message: String, options: CommitOptions) -> CommitResult,
    |s| s.commit(&message, &options)
);
session_command!(head_message() -> Option<String>, |s| s.head_message());
session_command!(stash_push(options: StashOptions) -> (), |s| s
    .stash_push(&options));
session_command!(
    stash_action(index: u32, oid: String, action: StashAction) -> (),
    |s| s.stash_action(index, &oid, action)
);

session_command!(checkout(target: CheckoutTarget) -> (), |s| s
    .checkout(&target));
session_command!(
    create_branch(name: String, start: String, checkout: bool) -> (),
    |s| s.create_branch(&name, &start, checkout)
);
session_command!(rename_branch(old: String, new_name: String) -> (), |s| s
    .rename_branch(&old, &new_name));
session_command!(delete_branch(name: String, force: bool) -> (), |s| s
    .delete_branch(&name, force));
session_command!(
    set_upstream(name: String, upstream: Option<String>) -> (),
    |s| s.set_upstream(&name, upstream.as_deref())
);
session_command!(
    create_tag(name: String, target: String, message: Option<String>) -> (),
    |s| s.create_tag(&name, &target, message.as_deref())
);
session_command!(delete_tag(name: String) -> (), |s| s.delete_tag(&name));
session_command!(op_state() -> Option<OpState>, |s| Ok::<_, git_core::Error>(s.op_state()));
session_command!(merge(rev: String, mode: MergeMode) -> OpOutcome, |s| s
    .merge(&rev, mode));
session_command!(
    rebase(onto: String, interactive: bool, rebase_merges: bool, autosquash: bool) -> OpOutcome,
    |s| s.rebase(&onto, interactive, rebase_merges, autosquash)
);
session_command!(history_plan(oids: Vec<String>) -> HistoryPlan, |s| s
    .history_plan(oids));
session_command!(
    commit_range(from: String, to: String) -> Vec<CommitLine>,
    |s| s.commit_range(from, to)
);
session_command!(edit_history(edit: HistoryEdit) -> Option<String>, |s| s
    .edit_history(edit));
session_command!(pick(oid: String, revert: bool) -> OpOutcome, |s| s
    .pick(&oid, revert));
session_command!(reset(oid: String, mode: ResetMode) -> (), |s| s
    .reset(&oid, mode));
session_command!(remotes() -> Vec<Remote>, |s| s.remotes());
session_command!(add_remote(name: String, url: String) -> (), |s| s
    .add_remote(&name, &url));
session_command!(remove_remote(name: String) -> (), |s| s
    .remove_remote(&name));
session_command!(rename_remote(old: String, new_name: String) -> (), |s| s
    .rename_remote(&old, &new_name));
session_command!(set_remote_url(name: String, url: String) -> (), |s| s
    .set_remote_url(&name, &url));
session_command!(worktrees() -> Vec<Worktree>, |s| s.worktrees());
session_command!(
    add_worktree(path: PathBuf, target: WorktreeTarget) -> (),
    |s| s.add_worktree(&path, &target)
);
session_command!(lock_worktree(path: PathBuf, locked: bool) -> (), |s| s
    .lock_worktree(&path, locked));
session_command!(prune_worktrees() -> (), |s| s.prune_worktrees());

#[tauri::command]
#[specta::specta]
async fn remove_worktree(
    app: tauri::AppHandle,
    session_id: u32,
    path: PathBuf,
    force: bool,
) -> Result<(), IpcError> {
    blocking(move || {
        let state = app.state::<AppState>();
        state.ensure_not_open(&path)?;
        Ok(state.session(session_id)?.remove_worktree(&path, force)?)
    })
    .await
}

#[tauri::command]
#[specta::specta]
async fn hosted_repo(
    app: tauri::AppHandle,
    session_id: u32,
) -> Result<Option<HostedRepo>, IpcError> {
    blocking(move || {
        let state = app.state::<AppState>();
        let session = state.session(session_id)?;
        Ok(state.hosted(&session)?.map(|(hosted, ..)| hosted))
    })
    .await
}

#[tauri::command]
#[specta::specta]
async fn pull_requests(
    app: tauri::AppHandle,
    session_id: u32,
) -> Result<Vec<PullRequest>, IpcError> {
    blocking(move || {
        let state = app.state::<AppState>();
        let (client, _, path) = state.hosting_client(&*state.session(session_id)?)?;
        Ok(client.pull_requests(&path)?)
    })
    .await
}

/// The CI results of those `oids` that have any.
#[tauri::command]
#[specta::specta]
async fn commit_statuses(
    app: tauri::AppHandle,
    session_id: u32,
    oids: Vec<String>,
) -> Result<Vec<CommitStatus>, IpcError> {
    blocking(move || {
        let state = app.state::<AppState>();
        let (client, _, path) = state.hosting_client(&*state.session(session_id)?)?;
        Ok(client.commit_statuses(&path, &oids)?)
    })
    .await
}

/// The branch new pull requests go into by default.
#[tauri::command]
#[specta::specta]
async fn default_branch(app: tauri::AppHandle, session_id: u32) -> Result<String, IpcError> {
    blocking(move || {
        let state = app.state::<AppState>();
        let (client, _, path) = state.hosting_client(&*state.session(session_id)?)?;
        Ok(client.default_branch(&path)?)
    })
    .await
}

/// Opens a pull request from a branch already pushed to `source_remote`.
#[tauri::command]
#[specta::specta]
async fn create_pull_request(
    app: tauri::AppHandle,
    session_id: u32,
    source_remote: String,
    options: NewPullRequest,
) -> Result<PullRequest, IpcError> {
    blocking(move || {
        let state = app.state::<AppState>();
        let session = state.session(session_id)?;
        let (client, account, path) = state.hosting_client(&session)?;
        let source = session
            .remotes()?
            .into_iter()
            .find(|r| r.name == source_remote)
            .and_then(|r| hosting::parse_remote(&r.push_url.or(r.fetch_url)?))
            .filter(|r| r.is_on(&account.url))
            .ok_or_else(|| {
                IpcError::internal(format!("{source_remote} is not on {}", account.url))
            })?;
        Ok(client.create_pull_request(&path, &source.path, &options)?)
    })
    .await
}

// `source` is the branch if it is on `remote` too. Returns the local branch.
network_command!(
    checkout_pull_request(remote: String, provider: Provider, number: u32, source: Option<String>) -> String,
    quiet: false,
    |s, c, p| s.checkout_pull_request(
        &PullRequestRef {
            remote: &remote,
            number,
            pull_ref: &provider.pull_request_ref(number),
            source: source.as_deref(),
        },
        c,
        p,
    )
);

session_command!(uses_lfs() -> bool, |s| Ok::<_, IpcError>(s.uses_lfs()));
session_command!(lfs_info() -> LfsInfo, |s| s.lfs_info());
session_command!(lfs_install() -> (), |s| s.lfs_install());
session_command!(lfs_track(pattern: String, lockable: bool) -> (), |s| s
    .lfs_track(&pattern, lockable));
session_command!(lfs_untrack(pattern: String) -> (), |s| s
    .lfs_untrack(&pattern));
network_command!(lfs_pull() -> String, quiet: false, |s, c, p| s.lfs_pull(c, p));
network_command!(lfs_locks() -> Vec<LfsLock>, quiet: false, |s, c, p| s
    .lfs_locks(c, p));
network_command!(lfs_lock(path: String) -> String, quiet: false, |s, c, p| s
    .lfs_lock(&path, c, p));
network_command!(
    lfs_unlock(id: String, force: bool) -> String,
    quiet: false,
    |s, c, p| s.lfs_unlock(&id, force, c, p)
);
session_command!(submodules() -> Vec<Submodule>, |s| s.submodules());
session_command!(sync_submodule(path: String) -> (), |s| s
    .sync_submodule(&path));
network_command!(
    update_submodules(paths: Vec<String>, latest: bool) -> String,
    quiet: false,
    |s, c, p| s.update_submodules(&paths, latest, c, p)
);
network_command!(
    add_submodule(url: String, path: String) -> String,
    quiet: false,
    |s, c, p| s.add_submodule(&url, &path, c, p)
);

#[tauri::command]
#[specta::specta]
async fn remove_submodule(
    app: tauri::AppHandle,
    session_id: u32,
    path: String,
) -> Result<(), IpcError> {
    blocking(move || {
        let state = app.state::<AppState>();
        let session = state.session(session_id)?;
        state.ensure_not_open(&session.dir().join(&path))?;
        Ok(session.remove_submodule(&path)?)
    })
    .await
}

session_command!(op_control(action: OpControl) -> OpOutcome, |s| s
    .op_control(action));
session_command!(conflict_file(path: String) -> ConflictFile, |s| s
    .conflict_file(&path));
session_command!(
    resolve_conflict(path: String, resolution: Resolution) -> (),
    |s| s.resolve_conflict(&path, &resolution)
);
session_command!(merge_tool(path: String) -> (), |s| s.merge_tool(&path));
session_command!(write_identity() -> (), |s| s.write_identity());
session_command!(undo_state() -> UndoState, |s| Ok::<_, git_core::Error>(s.undo_state()));
session_command!(undo() -> String, |s| s.undo());
session_command!(redo() -> String, |s| s.redo());

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
struct TerminalShell {
    id: String,
    name: String,
}

#[derive(Clone, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum TerminalEvent {
    /// Must be acknowledged with `terminal_ack`.
    Output {
        data: String,
    },
    Exit {
        code: u32,
    },
}

/// Installed shells, the default first.
#[tauri::command]
#[specta::specta]
async fn terminal_shells() -> Result<Vec<TerminalShell>, IpcError> {
    blocking(|| {
        Ok(pty::shells()
            .into_iter()
            .map(|s| TerminalShell {
                id: s.id.into(),
                name: s.name.into(),
            })
            .collect())
    })
    .await
}

/// Starts `shell` in the repository's folder and returns the terminal's id.
#[tauri::command]
#[specta::specta]
async fn terminal_open(
    app: tauri::AppHandle,
    session_id: u32,
    shell: String,
    cols: u16,
    rows: u16,
    on_event: Channel<TerminalEvent>,
) -> Result<u32, IpcError> {
    blocking(move || {
        let state = app.state::<AppState>();
        let session = state.session(session_id)?;
        let shell = pty::shells()
            .into_iter()
            .find(|s| s.id == shell)
            .ok_or_else(|| IpcError::internal(format!("{shell} is not installed")))?;
        let terminal = pty::Terminal::spawn(&shell, session.dir(), cols, rows, move |event| {
            let _ = on_event.send(match event {
                pty::Event::Output(data) => TerminalEvent::Output { data },
                pty::Event::Exit(code) => TerminalEvent::Exit { code },
            });
        })?;
        let id = state.next_id.fetch_add(1, Ordering::Relaxed);
        state
            .terminals
            .lock()
            .expect("terminals lock")
            .insert(id, terminal);
        Ok(id)
    })
    .await
}

#[tauri::command]
#[specta::specta]
fn terminal_write(state: State<'_>, id: u32, data: String) {
    if let Some(t) = state.terminals.lock().expect("terminals lock").get(&id) {
        t.write(data);
    }
}

#[tauri::command]
#[specta::specta]
fn terminal_resize(state: State<'_>, id: u32, cols: u16, rows: u16) -> Result<(), IpcError> {
    if let Some(t) = state.terminals.lock().expect("terminals lock").get(&id) {
        t.resize(cols, rows)?;
    }
    Ok(())
}

/// Reports that `chunks` output events have been shown.
#[tauri::command]
#[specta::specta]
fn terminal_ack(state: State<'_>, id: u32, chunks: u32) {
    if let Some(t) = state.terminals.lock().expect("terminals lock").get(&id) {
        t.ack(chunks);
    }
}

/// Ends the shell if it is still running.
#[tauri::command]
#[specta::specta]
fn terminal_close(state: State<'_>, id: u32) {
    state.terminals.lock().expect("terminals lock").remove(&id);
}

fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .events(collect_events![
            RepoChanged,
            AskpassPrompt,
            EditRequest,
            HelperClosed
        ])
        .commands(collect_commands![
            git_info,
            startup_paths,
            open_tabs,
            save_open_tabs,
            updates::app_info,
            updates::check_for_update,
            updates::install_update,
            preferences,
            save_preferences,
            recent_repos,
            remove_recent_repo,
            profiles,
            save_profile,
            delete_profile,
            repo_profile,
            set_repo_profile,
            write_identity,
            open_repo,
            init_repo,
            clone_repo,
            close_repo,
            refs,
            refs_state,
            load_graph,
            graph_rows,
            row_of,
            search,
            commit_details,
            commit_stats,
            file_diff,
            compare,
            compare_stats,
            compare_file,
            file_at,
            file_history,
            blame,
            status,
            working_diff,
            working_texts,
            apply_lines,
            stage_files,
            unstage_files,
            discard_files,
            ignore_path,
            create_commit,
            head_message,
            stash_push,
            stash_action,
            checkout,
            create_branch,
            rename_branch,
            delete_branch,
            set_upstream,
            create_tag,
            delete_tag,
            op_state,
            merge,
            rebase,
            history_plan,
            commit_range,
            edit_history,
            pick,
            reset,
            op_control,
            conflict_file,
            resolve_conflict,
            merge_tool,
            undo_state,
            undo,
            redo,
            terminal_shells,
            terminal_open,
            terminal_write,
            terminal_resize,
            terminal_ack,
            terminal_close,
            cancel_op,
            helper_reply,
            remotes,
            add_remote,
            remove_remote,
            rename_remote,
            set_remote_url,
            worktrees,
            add_worktree,
            remove_worktree,
            lock_worktree,
            prune_worktrees,
            accounts,
            browser_sign_in_providers,
            sign_in_with_token,
            sign_in_with_browser,
            remove_account,
            open_web_page,
            detected_editor,
            open_in_editor,
            show_in_explorer,
            hosted_repo,
            pull_requests,
            commit_statuses,
            default_branch,
            create_pull_request,
            checkout_pull_request,
            uses_lfs,
            lfs_info,
            lfs_install,
            lfs_track,
            lfs_untrack,
            lfs_pull,
            lfs_locks,
            lfs_lock,
            lfs_unlock,
            submodules,
            update_submodules,
            add_submodule,
            sync_submodule,
            remove_submodule,
            fetch,
            pull,
            push,
            push_ref,
        ])
}

/// Writes `src/bindings.ts`. Runs on debug startup and via
/// `cargo test -p trellis export_bindings`, which CI checks for drift.
#[cfg(debug_assertions)]
fn export_bindings(builder: &Builder<tauri::Wry>) {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/bindings.ts");
    builder
        .export(specta_typescript::Typescript::default(), path)
        .expect("failed to export TypeScript bindings");
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = specta_builder();
    #[cfg(debug_assertions)]
    export_bindings(&builder);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Found::default())
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            builder.mount_events(app);
            let config_dir = app.path().app_config_dir()?;
            let helper = HelperServer::new();
            let handle = app.handle().clone();
            helper.serve(move |event| {
                let _ = match event {
                    HelperEvent::Prompt(e) => e.emit(&handle),
                    HelperEvent::Edit(e) => e.emit(&handle),
                    HelperEvent::Closed(e) => e.emit(&handle),
                };
            });
            // Without the helper, git still uses Git Credential Manager if
            // configured, and the user's own editors.
            let git = Git::discover().map(|git| match helper.config() {
                Ok(config) => git.with_helper(config),
                Err(_) => git,
            });
            let settings = Settings::load(&config_dir);
            apply_appearance(app.handle(), &settings.preferences());
            app.manage(AppState {
                git: git.map_err(|e| e.to_string()),
                sessions: Mutex::default(),
                next_id: AtomicU32::new(1),
                settings,
                ops: Mutex::default(),
                helper,
                terminals: Mutex::default(),
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    #[test]
    fn export_bindings() {
        super::export_bindings(&super::specta_builder());
    }
}
