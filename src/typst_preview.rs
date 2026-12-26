use std::{
    cell::Cell,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};
use editor::{Editor, EditorEvent};
use gpui::{
    App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, Pixels, Subscription, Task,
    WeakEntity, Window, actions, canvas,
};
use language::Buffer;
use lsp::{LanguageServer, LanguageServerName};
use project::Project;
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};
use serde_json::{Value, json};
use ui::prelude::*;
use util::ResultExt as _;
use workspace::{Workspace, item::Item};
use wry::{MemoryUsageLevel, WebViewExtWindows};

#[path = "live_pages.rs"]
mod live_pages;
#[path = "live_preview.rs"]
mod live_preview;
use live_preview::Live;

actions!(
    typst,
    [
        /// Open a live Tinymist preview alongside the current Typst source.
        OpenPreviewToTheSide,
        /// Toggle source cursor tracking in this workspace's Typst preview.
        TogglePreviewSync,
        /// Switch Live between native drawing and Tinymist's web interface.
        TogglePreviewRenderer,
        /// Start a fresh preview using the current Tinymist server.
        RefreshPreview,
        /// Move the existing preview to a separate window, or dock it.
        TogglePreviewWindow,
        /// Build a searchable PDF from saved files.
        PreviewPdf,
        /// Correct literal text on a compiled PDF and save the Typst source.
        EditPdf,
        /// Build a draft PDF with placeholders for heavy figures.
        PreviewDraft,
        /// Switch between a one-shot compiler and the live server.
        ToggleLowMemory,
        /// Insert a table from the grid, clipboard, CSV or TSV.
        InsertTable,
        /// Optimize an image and insert a reference to its copy.
        OptimizeImage,
        /// Navigate the saved manuscript, including its chapters.
        DocumentOutline
    ]
);

pub fn init(cx: &mut App) {
    schedule_updates(cx);
    cx.observe_new(|workspace: &mut Workspace, window, _cx| {
        if window.is_none() {
            return;
        }
        workspace.register_action(|ws, _: &OpenPreviewToTheSide, window, cx| {
            if let Some(editor) = ws
                .item_for_action(window, cx)
                .and_then(|item| item.act_as::<Editor>(cx))
            {
                open(ws, editor, window, cx);
            }
        });
        workspace.register_action(|ws, _: &TogglePreviewSync, _, cx| {
            let existing = ws.items_of_type::<Preview>(cx).next();
            if let Some(view) = existing {
                view.update(cx, |this, cx| this.toggle(cx));
            }
        });
        workspace.register_action(|ws, _: &RefreshPreview, window, cx| {
            let existing = ws.items_of_type::<Preview>(cx).next();
            if let Some(view) = existing {
                view.update(cx, |this, cx| this.restart(window, cx));
            }
        });
    })
    .detach();
    tools_init(cx);
}

// Only program files move. Profiles and the restore record stay per user.
fn program_dir(root: &std::path::Path) -> PathBuf {
    let custom = std::fs::read(root.join("state.json"))
        .or_else(|_| {
            std::fs::read(
                root.with_file_name("ZedTypstRecovery")
                    .join("integration.json"),
            )
        })
        .ok()
        .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
        .and_then(|state| state.get("installDir")?.as_str().map(PathBuf::from));
    custom
        .filter(|dir| {
            matches!(dir.components().next(), Some(std::path::Component::Prefix(p))
            if matches!(p.kind(), std::path::Prefix::Disk(_)))
                && dir.is_absolute()
                && dir.file_name().is_some()
                && !dir
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
        })
        .unwrap_or_else(|| root.to_owned())
}

// The integrated install replaces just Zed.exe.
fn integrated_slot() -> Option<PathBuf> {
    static SLOT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    SLOT.get_or_init(|| {
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        let expected = local.join("Programs").join("Zed").join("Zed.exe");
        if !std::env::current_exe()
            .ok()?
            .as_os_str()
            .eq_ignore_ascii_case(expected.as_os_str())
        {
            return None;
        }
        let root = local.join("ZedTypst");
        // Keep the official profile isolated even if Manager was removed.
        let bytes = std::fs::read(root.join("integration.json"))
            .or_else(|_| std::fs::read(local.join("ZedTypstRecovery").join("integration.json")))
            .ok()?;
        let config: Value = serde_json::from_slice(&bytes).ok()?;
        let slot = config.get("slot")?.as_str()?;
        if slot.len() != 16 || !slot.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(program_dir(&root).join("versions").join(slot))
    })
    .clone()
}

pub fn managed_profile() -> Option<String> {
    integrated_slot()?;
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    Some(local.join("ZedTypst").join("data").to_str()?.to_owned())
}

fn application_dir() -> std::io::Result<PathBuf> {
    if let Some(slot) = integrated_slot() {
        return Ok(slot.join("app"));
    }
    let mut path = std::env::current_exe()?;
    path.pop();
    Ok(path)
}

// One timer per editor process, never one per window or preview. Only a
// Manager installation can opt in. The Manager rechecks consent and the lock.
fn schedule_updates(cx: &mut App) {
    let integrated = integrated_slot();
    if integrated.is_none()
        && std::env::var_os("ZED_TYPST_MANAGED").as_deref() != Some(std::ffi::OsStr::new("1"))
    {
        return;
    }
    let (Ok(exe), Some(local)) = (std::env::current_exe(), std::env::var_os("LOCALAPPDATA")) else {
        return;
    };
    let root = PathBuf::from(local).join("ZedTypst");
    let Some(slot) = integrated
        .as_deref()
        .or_else(|| exe.parent().and_then(|p| p.parent()))
    else {
        return;
    };
    if !slot.parent().is_some_and(|p| {
        p.as_os_str()
            .eq_ignore_ascii_case(program_dir(&root).join("versions").as_os_str())
    }) || !slot
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return;
    }
    let manager = program_dir(&root).join("Zed-Typst-Manager.exe");
    if integrated.is_some() {
        let path = manager.clone();
        let base = root.clone();
        cx.on_app_quit(move |_| {
            let base = base.clone();
            let path = path.clone();
            async move {
                if base.join("pending").is_file() {
                    util::command::new_command(path)
                        .current_dir(base)
                        .arg("--finish")
                        .spawn()
                        .log_err();
                }
            }
        })
        .detach();
    }
    cx.spawn(async move |cx| {
        let mut immediate = integrated.is_some();
        loop {
            if !immediate {
                cx.background_executor()
                    .timer(Duration::from_secs(6 * 3600 + 15))
                    .await;
            }
            immediate = false;
            if !manager.is_file() {
                break;
            }
            if let Err(error) = util::command::new_command(&manager)
                .current_dir(&root)
                .arg("--auto")
                .status()
                .await
            {
                log::warn!("Zed Typst update check failed: {error}");
            }
        }
    })
    .detach();
}

fn path_of(buffer: &Entity<Buffer>, cx: &App) -> Option<PathBuf> {
    let path = buffer.read(cx).file()?.as_local()?.abs_path(cx);
    path.extension()?
        .eq_ignore_ascii_case("typ")
        .then_some(path)
}

fn source(editor: &Entity<Editor>, cx: &App) -> Option<Entity<Buffer>> {
    let buffer = editor.read(cx).buffer().read(cx).as_singleton()?;
    path_of(&buffer, cx)?;
    Some(buffer)
}

pub fn is_typst(editor: &Entity<Editor>, cx: &App) -> bool {
    source(editor, cx).is_some()
}

pub fn open(
    ws: &mut Workspace,
    editor: Entity<Editor>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let Some(root) = source(&editor, cx) else {
        return;
    };
    let preview = ws.items_of_type::<Preview>(cx).next();
    if let Some(preview) = preview {
        preview.update(cx, |this, cx| {
            this.watch(&editor, window, cx);
            if this.root != root || this.failed {
                if this.root != root {
                    this.resume(cx);
                    this.mode = Mode::Live;
                    this.pdf_job = None;
                    this.pdf_note = None;
                    this.page = 1;
                    this.clear_page(cx);
                }
                this.root = root;
                this.restart(window, cx);
            } else {
                this.schedule_sync(cx);
            }
        });
        ws.activate_item(&preview, false, false, window, cx);
        window.focus(&editor.focus_handle(cx), cx);
        return;
    }
    let Some(origin) = ws.pane_for_item_id(editor.entity_id()) else {
        return;
    };
    let pane = ws.adjacent_pane_of(&origin, window, cx);
    let workspace = cx.entity();
    let project = ws.project().clone();
    let view = cx.new(|cx| Preview::new(workspace, project, root, editor.clone(), window, cx));
    pane.update(cx, |pane, cx| {
        pane.add_item(Box::new(view), false, false, None, window, cx)
    });
    // Creating a split focuses its new pane. Keep typing and LSP showDocument
    // in the original pane so jumping to an include keeps the preview visible.
    cx.defer_in(window, move |_, window, cx| {
        window.focus(&editor.focus_handle(cx), cx);
    });
}

async fn command(
    server: &LanguageServer,
    name: &str,
    arguments: Vec<Value>,
) -> Result<Option<Value>> {
    server
        .request::<lsp::request::ExecuteCommand>(
            lsp::ExecuteCommandParams {
                command: name.to_owned(),
                arguments,
                ..Default::default()
            },
            Duration::from_secs(15),
        )
        .await
        .into_response()
}

#[derive(Clone)]
struct Session {
    server: Arc<LanguageServer>,
    id: String,
}

impl Session {
    async fn start(&self, path: PathBuf, web: bool) -> Result<u16> {
        let result = command(
            &self.server,
            "tinymist.doStartPreview",
            vec![json!([
                "--task-id",
                self.id,
                "--data-plane-host",
                "127.0.0.1:0",
                "--partial-rendering",
                "true",
                path
            ])],
        )
        .await?
        .context("Tinymist returned no preview address")?;
        let (primary, alternate) = if web {
            ("staticServerPort", "dataPlanePort")
        } else {
            ("dataPlanePort", "staticServerPort")
        };
        let port = result[primary]
            .as_u64()
            .or_else(|| result[alternate].as_u64())
            .and_then(|n| u16::try_from(n).ok())
            .context("Invalid Tinymist preview address")?;
        ensure!(port != 0, "Missing Tinymist preview port");
        Ok(port)
    }

    fn stop(self, cx: &mut App) {
        cx.spawn(async move |_| {
            command(&self.server, "tinymist.doKillPreview", vec![json!(self.id)])
                .await
                .log_err();
        })
        .detach();
    }

    async fn scroll(&self, path: &PathBuf, pos: lsp::Position) {
        command(
            &self.server,
            "tinymist.scrollPreview",
            vec![
                json!(self.id),
                json!({
                    "event": "panelScrollTo", "filepath": path, "line": pos.line, "character": pos.character
                }),
            ],
        )
        .await
        .log_err();
    }
}

// Wry borrows a live HWND only for synchronous child creation on the UI thread.
struct Parent(RawWindowHandle);
impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: The handle comes directly from the owning GPUI window. No
        // suspension or thread change occurs between lookup and construction.
        Ok(unsafe { WindowHandle::borrow_raw(self.0) })
    }
}

fn preview_assets() -> std::io::Result<PathBuf> {
    Ok(application_dir()?.join("preview-v2"))
}

struct Surface {
    view: wry::WebView,
    bounds: Cell<Option<Bounds<Pixels>>>,
    clicked: Rc<Cell<Option<Instant>>>,
}

impl Surface {
    fn new(handle: RawWindowHandle, port: u16, ready: Arc<AtomicBool>) -> Result<Self> {
        Self::at_url(handle, format!("http://127.0.0.1:{port}/"), ready, false)
    }

    fn at_url(
        handle: RawWindowHandle,
        url: String,
        ready: Arc<AtomicBool>,
        pdf: bool,
    ) -> Result<Self> {
        let allowed = url.clone();
        let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("Missing LOCALAPPDATA")?)
            .join("ZedTypstLive")
            .join("WebView2");
        std::fs::create_dir_all(&dir)?;
        let mut context = wry::WebContext::new(Some(dir));
        let clicked = Rc::new(Cell::new(None));
        let click_time = clicked.clone();
        let view = wry::WebViewBuilder::new_with_web_context(&mut context)
            .with_visible(false)
            .with_focused(false)
            .with_devtools(false)
            .with_clipboard(false)
            .with_hotkeys_zoom(false)
            .with_initialization_script(if pdf {
                ""
            } else {
                r#"
                document.addEventListener("pointerdown", event => {
                    if (event.isTrusted && event.button === 0) window.ipc.postMessage("pointer");
                }, true);
                document.addEventListener("DOMContentLoaded", () => {
                    const observer = new MutationObserver(check);
                    function check() {
                        if (document.querySelector(".typst-page canvas, .typst-page svg, .tsel")) {
                            observer.disconnect();
                            window.ipc.postMessage("rendered");
                        }
                    }
                    observer.observe(document.body, { childList: true, subtree: true });
                    check();
                    setTimeout(() => observer.disconnect(), 15000);
                }, {once: true});
            "#
            })
            .with_ipc_handler(move |request| {
                if request.body() == "rendered" {
                    ready.store(true, Ordering::Release);
                } else if request.body() == "pointer" {
                    click_time.set(Some(Instant::now()));
                }
            })
            .with_navigation_handler(move |target| {
                target == allowed
                    || target == "about:blank"
                    || (pdf && target.split('#').next() == Some(allowed.as_str()))
            })
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_url(url)
            .build_as_child(&Parent(handle))?;
        Ok(Self {
            view,
            clicked,
            bounds: Cell::new(None),
        })
    }

    fn hide(&self) {
        if self.bounds.take().is_some() {
            self.view.set_visible(false).log_err();
            self.view
                .set_memory_usage_level(MemoryUsageLevel::Low)
                .log_err();
        }
    }

    fn place(&self, bounds: Bounds<Pixels>) {
        if self.bounds.get() == Some(bounds) {
            return;
        }
        if bounds.size.width <= px(1.) || bounds.size.height <= px(1.) {
            self.hide();
            return;
        }
        let num = |value: Pixels| f64::from(f32::from(value));
        let rect = wry::Rect {
            position: wry::dpi::LogicalPosition::new(num(bounds.origin.x), num(bounds.origin.y))
                .into(),
            size: wry::dpi::LogicalSize::new(num(bounds.size.width), num(bounds.size.height))
                .into(),
        };
        if self.view.set_bounds(rect).log_err().is_some()
            && self.bounds.replace(Some(bounds)).is_none()
        {
            self.view
                .set_memory_usage_level(MemoryUsageLevel::Normal)
                .log_err();
            self.view.set_visible(true).log_err();
        }
    }
}

struct Preview {
    focus: FocusHandle,
    root: Entity<Buffer>,
    project: Entity<Project>,
    workspace: WeakEntity<Workspace>,
    editor: WeakEntity<Editor>,
    selection: Option<Subscription>,
    sync_task: Option<Task<()>>,
    idle_task: Option<Task<()>>,
    sleeping: bool,
    more_tools: bool,
    features: [bool; 4],
    session: Option<Session>,
    surface: Option<Rc<Surface>>,
    live: Option<Entity<Live>>,
    web: bool,
    generation: u64,
    status: SharedString,
    failed: bool,
    follow: bool,
    reverse_jump: Option<Instant>,
    mode: Mode,
    light: Option<project::lsp_store::OpenLspBufferHandle>,
    page: u32,
    pages: u32,
    raster: Option<Entity<PrintedPage>>,
    pdf_job: Option<Task<()>>,
    pdf_pending: bool,
    pdf_note: Option<SharedString>,
    floating: Option<gpui::WindowHandle<Floating>>,
    moving: bool,
    saves: Option<Subscription>,
}

impl Preview {
    fn new(
        workspace: Entity<Workspace>,
        project: Entity<Project>,
        root: Entity<Buffer>,
        editor: Entity<Editor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let features = settings_ui::typst_features::enabled();
        let mut this = Self {
            focus: cx.focus_handle(),
            root,
            project: project.clone(),
            workspace: workspace.downgrade(),
            editor: editor.downgrade(),
            selection: None,
            sync_task: None,
            idle_task: None,
            sleeping: false,
            more_tools: false,
            features,
            session: None,
            surface: None,
            live: None,
            web: !settings_ui::typst_features::native_live(&features),
            generation: 0,
            status: "".into(),
            failed: false,
            follow: true,
            reverse_jump: None,
            mode: Mode::Live,
            light: None,
            page: 1,
            pages: 1,
            raster: None,
            pdf_job: None,
            pdf_pending: false,
            pdf_note: None,
            floating: None,
            moving: false,
            saves: None,
        };
        this.watch(&editor, window, cx);
        cx.observe_window_activation(window, |p, window, cx| {
            if window.is_window_active() {
                p.features = settings_ui::typst_features::enabled();
                let web = !settings_ui::typst_features::native_live(&p.features);
                if web != p.web {
                    p.web = web;
                    if p.mode == Mode::Live && !p.sleeping {
                        p.restart(window, cx);
                    }
                }
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&workspace, window, |this, ws, event: &workspace::Event, window, cx| {
            if matches!(event, workspace::Event::ActiveItemChanged)
                // Avoid act_as here: when this preview itself becomes active,
                // that fallback would re-borrow it inside its own event handler.
                && let Some(editor) = ws.read(cx).active_item(cx).and_then(|item| item.downcast::<Editor>())
                && editor.entity_id() != this.editor.entity_id()
                && source(&editor, cx).is_some()
            {
                this.watch(&editor, window, cx);
                this.schedule_sync(cx);
            }
        })
        .detach();
        cx.observe_in(&workspace, window, |this, ws, window, cx| {
            if let Some(surface) = &this.surface {
                if this.floating.is_some() {
                    return;
                }
                if Self::covered(&ws, window, cx) {
                    surface.hide();
                } else if surface.bounds.get().is_none() {
                    cx.notify();
                }
            }
        })
        .detach();
        cx.subscribe_in(
            &project,
            window,
            |this, _, event: &project::Event, window, cx| match event {
                project::Event::LanguageServerRemoved(id)
                    if this
                        .session
                        .as_ref()
                        .is_some_and(|s| s.server.server_id() == *id) =>
                {
                    this.restart(window, cx);
                }
                project::Event::LanguageServerAdded(_, name, _)
                    if this.mode == Mode::Live
                        && this.failed
                        && name == &LanguageServerName::new_static("tinymist") =>
                {
                    this.restart(window, cx);
                }
                project::Event::LanguageServerShowDocument(request) if request.take_focus => {
                    if request.selection.is_some()
                        && request.uri.as_str().ends_with(".typ")
                        && this
                            .live
                            .as_ref()
                            .is_some_and(|v| v.update(cx, |v, _| v.take_click()))
                    {
                        this.sync_task = None;
                        this.reverse_jump = Some(Instant::now());
                        if this.floating.is_some() {
                            window.activate_window();
                        }
                        if let Some(editor) = this.editor.upgrade() {
                            window.focus(&editor.focus_handle(cx), cx);
                        }
                        log::debug!("Live reverse jump {:?}", request.selection);
                    }
                    if let Some(surface) = &this.surface
                        && surface.bounds.get().is_some()
                        && request.selection.is_some()
                        && request.uri.as_str().ends_with(".typ")
                        && surface
                            .clicked
                            .take()
                            .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
                    {
                        this.sync_task = None;
                        this.reverse_jump = Some(Instant::now());
                        surface.view.focus_parent().log_err();
                        if let Some(editor) = this.editor.upgrade() {
                            window.focus(&editor.focus_handle(cx), cx);
                        }
                    }
                }
                _ => {}
            },
        )
        .detach();
        cx.on_release(|this, cx| {
            this.stop(cx);
            this.resume(cx);
            if let Some(handle) = this.floating.take() {
                cx.defer(move |cx| {
                    handle.update(cx, |_, win, _| win.remove_window()).ok();
                });
            }
        })
        .detach();
        this.restart(window, cx);
        this
    }

    fn covered(ws: &Entity<Workspace>, window: &mut Window, cx: &mut App) -> bool {
        ws.update(cx, |ws, cx| {
            ws.zoomed_item().is_some() || ws.has_active_modal(window, cx)
        })
    }

    fn watch(&mut self, editor: &Entity<Editor>, window: &mut Window, cx: &mut Context<Self>) {
        self.saves = Some(
            cx.subscribe_in(editor, window, |p, _, ev: &EditorEvent, win, cx| {
                if matches!(ev, EditorEvent::Saved) && p.mode != Mode::Live {
                    p.compile_pdf(win, true, cx);
                }
            }),
        );
        log::debug!("Typst preview tracking editor {:?}", editor.entity_id());
        self.editor = editor.downgrade();
        self.selection = Some(cx.subscribe(editor, |this, _, event: &EditorEvent, cx| {
            if matches!(event, EditorEvent::SelectionsChanged { .. }) {
                this.schedule_sync(cx);
            }
        }));
    }

    fn schedule_sync(&mut self, cx: &mut Context<Self>) {
        self.sync_task = None;
        if self.mode != Mode::Live
            || (!self.live.as_ref().is_some_and(|v| v.read(cx).visible())
                && self
                    .surface
                    .as_ref()
                    .is_none_or(|s| s.bounds.get().is_none()))
            || self
                .reverse_jump
                .is_some_and(|t| t.elapsed() < Duration::from_millis(150))
        {
            return;
        }
        let Some(session) = self.session.clone().filter(|_| self.follow) else {
            return;
        };
        self.sync_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(45))
                .await;
            let Some((path, pos)) = this
                .update(cx, |this, cx| {
                    let editor = this.editor.upgrade()?;
                    let path = path_of(&source(&editor, cx)?, cx)?;
                    let pos = editor.update(cx, |editor, cx| {
                        let snapshot = editor.display_snapshot(cx);
                        let point = editor.selections.newest(&snapshot).head();
                        let buffer = snapshot.buffer_snapshot();
                        // There is no source span at EOF. Use the preceding
                        // visible character and preserve UTF-16 boundaries.
                        if point == buffer.text_summary().lines_utf16() {
                            let mut offset = buffer.len();
                            for ch in buffer.reversed_chars_at(offset).take(128) {
                                offset = offset - ch.len_utf8();
                                if !ch.is_whitespace() {
                                    return language::point_to_lsp(
                                        buffer.offset_to_point_utf16(offset),
                                    );
                                }
                            }
                        }
                        language::point_to_lsp(point)
                    });
                    Some((path, pos))
                })
                .ok()
                .flatten()
            else {
                return;
            };
            session.scroll(&path, pos).await;
        }));
    }

    fn stop(&mut self, cx: &mut App) {
        self.sync_task = None;
        self.clear_live(cx);
        // The detached window can also own the previous renderer.
        self.clear_page(cx);
        if let Some(surface) = self.surface.take() {
            surface.hide();
        }
        if let Some(session) = self.session.take() {
            session.stop(cx);
        }
    }

    fn lookup(&self, cx: &App) -> Option<(Arc<LanguageServer>, PathBuf)> {
        let path = path_of(&self.root, cx)?;
        let project = self.project.read(cx);
        let id = project.language_server_id_for_name(
            self.root.read(cx),
            &LanguageServerName::new_static("tinymist"),
            cx,
        )?;
        let server = project.lsp_store().read(cx).language_server_for_id(id)?;
        Some((server, path))
    }

    fn restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sleeping = false;
        self.idle_task = None;
        if self.mode != Mode::Live {
            self.compile_pdf(window, true, cx);
            return;
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        self.stop(cx);
        self.failed = false;
        self.status = "Starting Tinymist…".into();
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        self.generation = serial;
        let web = self.web;
        let owner = Window::window_handle(window);
        cx.notify();
        // Keep this request alive even if the tab closes, so any late successful
        // response can still be paired with doKillPreview.
        cx.spawn(async move |this, cx| {
            let mut attempts = 0;
            let (server, path) = loop {
                let Ok(Some(result)) = this.update(cx, |this, cx| (this.generation == serial).then(|| this.lookup(cx))) else { return };
                if let Some(found) = result {
                    break found;
                }
                attempts += 1;
                if attempts >= 80 {
                    this.update(cx, |this, cx| this.fail(serial, "Tinymist unavailable. Check the Typst extension and project trust, then retry.".into(), cx)).ok();
                    return;
                }
                cx.background_executor().timer(Duration::from_millis(250)).await;
            };
            let session = Session {
                server,
                id: format!("zed-{}-{serial}", std::process::id()),
            };
            let ready = Arc::new(AtomicBool::new(false));
            let result = session.start(path.clone(), web).await.and_then(|port| {
                if !web {
                    return Ok((port, None));
                }
                ensure!(this.update(cx, |this, _| this.generation == serial)?, "Preview closed");
                // WebView2 pumps window messages. Release all GPUI borrows first.
                let handle = owner.update(cx, |_, win, _| HasWindowHandle::window_handle(win).ok().map(|h| h.as_raw()))?.context("Window closed")?;
                Surface::new(handle, port, ready.clone()).map(|surface| (port, Some(surface)))
            });
            let installed = this
                .update(cx, |this, cx| {
                    if serial != this.generation {
                        return false;
                    }
                    match result {
                        Ok((port, surface)) => {
                            this.session = Some(session.clone());
                            if let Some(surface) = surface {
                                this.mount(surface, cx);
                            } else {
                                let origin = (cx.weak_entity(), owner);
                                let view = cx.new(|cx| Live::new(session.clone(), path, port, ready.clone(), this.follow, origin, cx));
                                if let Some(handle) = this.floating {
                                    handle
                                        .update(cx, |f, _, cx| {
                                            f.live = Some(view.clone());
                                            cx.notify();
                                        })
                                        .ok();
                                }
                                this.live = Some(view);
                            }
                            cx.notify();
                            true
                        }
                        Err(error) => {
                            this.fail(serial, format!("Preview error: {error}").into(), cx);
                            false
                        }
                    }
                })
                .unwrap_or(false);
            if !installed {
                cx.update(|cx| session.stop(cx));
                return;
            }
            // Sending panelScrollTo before the first page renders loses the
            // initial cursor location when opening a long manuscript.
            for _ in 0..100 {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                if this.upgrade().is_none() {
                    return;
                }
                if ready.load(Ordering::Acquire) {
                    break;
                }
            }
            this.update(cx, |this, cx| {
                if this.generation == serial {
                    this.schedule_sync(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn fail(&mut self, serial: u64, message: SharedString, cx: &mut Context<Self>) {
        if serial == self.generation {
            self.failed = true;
            self.status = message;
            cx.notify();
        }
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        self.follow = !self.follow;
        if let Some(view) = &self.live {
            view.update(cx, |v, _| v.follow(self.follow));
        }
        self.schedule_sync(cx);
        cx.notify();
    }

    fn toggle_renderer(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if self.mode == Mode::Live {
            self.web = !self.web;
            self.pdf_note = settings_ui::typst_features::set_native_live(!self.web)
                .err()
                .map(|e| format!("Preview changed, but could not save the preference: {e}").into());
            self.restart(win, cx);
        }
    }
    fn clear_live(&mut self, cx: &mut App) {
        if self.live.take().is_some()
            && let Some(handle) = self.floating
        {
            handle
                .update(cx, |f, _, cx| {
                    f.live = None;
                    cx.notify();
                })
                .ok();
        }
    }
    fn zoom(&self, direction: i32, cx: &mut Context<Self>) {
        if let Some(view) = &self.live {
            view.update(cx, |v, cx| v.zoom(1.2f32.powi(direction), None, cx));
            return;
        }
        if let Some(surface) = &self.surface {
            static ZOOM: std::sync::OnceLock<std::io::Result<String>> = std::sync::OnceLock::new();
            let zoom =
                ZOOM.get_or_init(|| std::fs::read_to_string(preview_assets()?.join("zoom.js")));
            let Ok(source) = zoom else {
                log::error!("Could not load preview-v2/zoom.js");
                return;
            };
            let script = format!("{source}({direction})");
            surface.view.evaluate_script(&script).log_err();
        }
    }
}

impl EventEmitter<()> for Preview {}
impl Focusable for Preview {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Item for Preview {
    type Event = ();
    fn tab_content_text(&self, _: usize, cx: &App) -> SharedString {
        let path = path_of(&self.root, cx);
        let name = path
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("Typst");
        format!("Preview · {name}").into()
    }

    fn deactivated(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.floating.is_some() {
            return;
        }
        log::debug!("Typst preview deactivated");
        if let Some(view) = &self.live {
            view.update(cx, |v, _| v.hide());
        }
        self.sync_task = None;
        if let Some(surface) = &self.surface {
            surface.hide()
        }
        // Preserve manually scrolled previews, detached windows and PDF edits.
        // Reclaim only a genuinely hidden Live tab after a grace period.
        if self.mode == Mode::Live && self.follow && !self.sleeping {
            self.idle_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_secs(120))
                    .await;
                this.update(cx, |p, cx| {
                    if p.mode == Mode::Live
                        && p.follow
                        && p.floating.is_none()
                        && (p.live.as_ref().is_some_and(|v| !v.read(cx).visible())
                            || p.surface.as_ref().is_some_and(|s| s.bounds.get().is_none()))
                    {
                        p.generation = 0;
                        p.sleeping = true;
                        p.stop(cx);
                        log::debug!("Released hidden Typst preview");
                    }
                })
                .ok();
            }));
        }
    }
}

impl Render for Preview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.idle_task = None;
        if self.sleeping {
            self.restart(window, cx);
        }
        let mut body = v_flex()
            .size_full()
            .track_focus(&self.focus)
            .child(self.tools(cx));
        if self.more_tools {
            body = body.child(self.extra_tools(cx));
        }
        if let Some(note) = &self.pdf_note {
            body = body.child(div().px_2().text_sm().child(note.clone()));
        }
        if self.floating.is_some() {
            return body.child(div().p_3().child("Preview in separate window"));
        }
        if let Some(live) = &self.live {
            return body.child(live.clone());
        }
        if let Some(page) = &self.raster {
            return body.child(page.clone());
        }
        if let Some(surface) = self.surface.clone() {
            if self
                .workspace
                .upgrade()
                .is_some_and(|ws| Self::covered(&ws, window, cx))
            {
                surface.hide();
            } else {
                body = body.child(
                    canvas(|_, _, _| (), move |bounds, _, _, _| surface.place(bounds))
                        .flex_1()
                        .w_full(),
                );
            }
        } else {
            body = body.child(div().p_3().child(self.status.clone()));
        }
        body
    }
}

include!("typst_tools.rs");
include!("pdf_edit.rs");
