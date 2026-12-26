// SPDX-License-Identifier: GPL-3.0-or-later
use editor::{SelectionEffects, scroll::Autoscroll};
use project::trusted_worktrees::TrustedWorktrees;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Live,
    Pdf,
    Edit,
    Draft,
    Page,
}

fn workspace_root(
    project: &Entity<Project>,
    path: &std::path::Path,
    cx: &mut App,
) -> Result<PathBuf> {
    let (tree, _) = project
        .read(cx)
        .find_worktree(path, cx)
        .context("Open the document in a local workspace")?;
    let id = tree.read(cx).id();
    let store = project.read(cx).worktree_store();
    let trusted = TrustedWorktrees::try_get_global(cx)
        .is_some_and(|t| t.update(cx, |t, cx| t.can_trust(&store, id, cx)));
    ensure!(trusted, "Trust the project before using Typst tools.");
    if tree.read(cx).is_single_file() {
        Ok(path
            .parent()
            .context("Missing source directory")?
            .to_owned())
    } else {
        Ok(tree.read(cx).abs_path().to_path_buf())
    }
}

async fn run_tool(
    kind: &str,
    file: &std::path::Path,
    root: &std::path::Path,
    force: bool,
) -> Result<String> {
    let exe = application_dir()?.join("TypstTools.exe");
    ensure!(
        exe.is_file(),
        "TypstTools.exe is missing. Reinstall Zed Typst."
    );
    let output = util::command::new_command(&exe)
        .current_dir(exe.parent().context("Missing app directory")?)
        .arg(kind)
        .arg(file)
        .arg(root)
        .arg(if force { "refresh" } else { "cached" })
        .kill_on_drop(true)
        .output()
        .await?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?
        .trim_start_matches('\u{feff}')
        .to_string())
}

fn run_editor_tool(
    ws: &mut Workspace,
    editor: Entity<Editor>,
    kind: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let Some(buffer) = source(&editor, cx) else {
        return;
    };
    let Some(path) = path_of(&buffer, cx) else {
        return;
    };
    let root = match workspace_root(ws.project(), &path, cx) {
        Ok(r) => r,
        Err(err) => {
            ws.show_error(err, cx);
            return;
        }
    };
    let selection = editor.read(cx).selections.newest_anchor().clone();
    let version = buffer.read(cx).version();
    let editor = editor.downgrade();
    cx.spawn_in(window, async move |ws, cx| {
        let result = run_tool(kind, &path, &root, false).await;
        let text = match result {
            Err(err) => {
                ws.update(cx, |ws, cx| ws.show_error(err, cx)).ok();
                return Ok(());
            }
            Ok(t) if t.is_empty() => return Ok(()),
            Ok(t) => t,
        };
        if kind == "outline" {
            let (name, line): (PathBuf, u32) = serde_json::from_str(&text)?;
            ensure!(
                name.starts_with(&root)
                    && name
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("typ")),
                "Unexpected outline target"
            );
            let item = ws
                .update_in(cx, |ws, win, cx| {
                    ws.open_abs_path(name, Default::default(), win, cx)
                })?
                .await?;
            cx.update(|win, cx| {
                if let Some(ed) = item.downcast::<Editor>() {
                    ed.update(cx, |ed, cx| {
                        let snapshot = ed.display_snapshot(cx);
                        let buf = snapshot.buffer_snapshot();
                        let row = line.min(buf.max_point().row);
                        let at = buf.point_to_offset(language::Point::new(row, 0));
                        ed.change_selections(
                            SelectionEffects::scroll(Autoscroll::center()),
                            win,
                            cx,
                            |s| s.select_ranges(vec![at..at]),
                        );
                        win.focus(&ed.focus_handle(cx), cx);
                    });
                }
            })?;
            return Ok(());
        }
        ws.update_in(cx, |ws, win, cx| {
            if let Some(ed) = editor.upgrade()
                && source(&ed, cx).as_ref() == Some(&buffer)
                && buffer.read(cx).version() == version
                && ed.read(cx).selections.newest_anchor() == &selection
                && ed.read(cx).selections.count() == 1
                && ws
                    .active_item(cx)
                    .is_some_and(|item| item.item_id() == ed.entity_id())
            {
                ed.update(cx, |ed, cx| ed.insert(&text, win, cx));
                win.activate_window();
                win.focus(&ed.focus_handle(cx), cx);
            } else {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                ws.show_error(
                    anyhow::anyhow!("Source or selection changed. Copied Typst to clipboard."),
                    cx,
                );
            }
        })?;
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
}

fn tools_init(cx: &mut App) {
    cx.observe_new(|ws: &mut Workspace, window, _cx| {
        if window.is_none() {
            return;
        }
        macro_rules! tool {
            ($name:ty,$kind:literal) => {
                ws.register_action(|ws, _: &$name, win, cx| {
                    let editor = if $kind == "outline" {
                        ws.items_of_type::<Preview>(cx).next().and_then(|v| {
                            let root = &v.read(cx).root;
                            ws.items_of_type::<Editor>(cx)
                                .find(|ed| source(ed, cx).as_ref() == Some(root))
                        })
                    } else {
                        None
                    };
                    if let Some(editor) = editor.or_else(|| {
                        ws.item_for_action(win, cx)
                            .and_then(|item| item.act_as::<Editor>(cx))
                    }) {
                        run_editor_tool(ws, editor, $kind, win, cx);
                    }
                });
            };
        }
        tool!(InsertTable, "table");
        tool!(OptimizeImage, "image");
        tool!(DocumentOutline, "outline");
        macro_rules! preview_action {
            ($name:ty,$call:expr) => {
                ws.register_action(|ws, _: &$name, win, cx| {
                    if ws.items_of_type::<Preview>(cx).next().is_none()
                        && let Some(editor) = ws
                            .item_for_action(win, cx)
                            .and_then(|item| item.act_as::<Editor>(cx))
                    {
                        open(ws, editor, win, cx);
                    }
                    let current = ws.items_of_type::<Preview>(cx).next();
                    if let Some(v) = current {
                        ws.activate_item(&v, false, false, win, cx);
                        v.update(cx, |v, cx| ($call)(v, win, cx));
                    }
                });
            };
        }
        preview_action!(TogglePreviewWindow, Preview::float);
        preview_action!(TogglePreviewRenderer, Preview::toggle_renderer);
        preview_action!(PreviewPdf, |v: &mut Preview, w, c| v.switch(
            Mode::Pdf,
            w,
            c
        ));
        preview_action!(EditPdf, |v: &mut Preview, w, c| v.switch(Mode::Edit, w, c));
        preview_action!(PreviewDraft, |v: &mut Preview, w, c| v.switch(
            Mode::Draft,
            w,
            c
        ));
        preview_action!(ToggleLowMemory, Preview::toggle_light);
    })
    .detach();
}

fn hwnd(win: &Window) -> Result<isize> {
    match HasWindowHandle::window_handle(win)?.as_raw() {
        RawWindowHandle::Win32(h) => Ok(h.hwnd.get()),
        _ => anyhow::bail!("Expected a Windows window"),
    }
}

// The cache belongs to this page, so navigating drops the previous decoded image.
enum PrintedOutput {
    Pdf(Surface),
    Editable(Surface, smol::channel::Receiver<String>, String),
    Page(PathBuf, u32, u32),
}
struct PrintedPage(PathBuf);
impl Render for PrintedPage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .image_cache(gpui::retain_all("printed-page"))
            .id("typst-page")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(gpui::img(self.0.clone()).w_full().h_auto())
    }
}

struct Floating {
    live: Option<Entity<Live>>,
    surface: Option<Rc<Surface>>,
    raster: Option<Entity<PrintedPage>>,
    home: isize,
}

impl Render for Floating {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if let Some(live) = &self.live {
            return v_flex().size_full().child(live.clone()).into_any_element();
        }
        let surface = self.surface.clone();
        if let Some(page) = &self.raster {
            return v_flex().size_full().child(page.clone()).into_any_element();
        }
        div()
            .size_full()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, _, _| {
                        if let Some(s) = surface {
                            s.place(bounds);
                        }
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }
}

impl Preview {
    fn clear_page(&mut self, cx: &mut App) {
        self.raster = None;
        if let Some(handle) = self.floating {
            handle
                .update(cx, |f, _, cx| {
                    f.raster = None;
                    // Release a detached WebView when changing rendering engines.
                    if let Some(view) = f.surface.take() {
                        view.hide();
                    }
                    cx.notify();
                })
                .ok();
        }
    }
    fn mount_page(&mut self, file: PathBuf, index: u32, total: u32, cx: &mut Context<Self>) {
        self.page = index;
        self.pages = total;
        let page = cx.new(|_| PrintedPage(file));
        if let Some(handle) = self.floating {
            handle
                .update(cx, |f, _, cx| {
                    f.raster = Some(page.clone());
                    cx.notify();
                })
                .ok();
        }
        self.raster = Some(page);
    }
    fn mount(&mut self, surface: Surface, cx: &mut Context<Self>) {
        let surface = Rc::new(surface);
        if let Some(handle) = self.floating {
            let ok = handle
                .update(cx, |float, win, cx| {
                    surface.view.reparent(hwnd(win)?)?;
                    float.surface = Some(surface.clone());
                    cx.notify();
                    anyhow::Ok(())
                })
                .and_then(|r| r)
                .log_err()
                .is_some();
            if !ok {
                self.floating = None;
            }
        }
        self.surface = Some(surface);
    }

    fn float(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if self.moving {
            return;
        }
        if let Some(handle) = self.floating.take() {
            handle
                .update(cx, |float, win, _| {
                    if let Some(surface) = float.surface.take() {
                        surface.hide();
                        surface.view.reparent(float.home).log_err();
                    }
                    win.remove_window();
                })
                .ok();
            cx.notify();
            return;
        }
        let Some(home) = hwnd(win).log_err() else {
            return;
        };
        self.moving = true;
        let preview = cx.weak_entity();
        let task = cx.open_window(gpui::WindowOptions::default(), move |win, cx| {
            win.set_window_title("Typst Preview");
            win.on_window_should_close(cx, move |_, cx| {
                preview
                    .update(cx, |p, cx| {
                        if let Some(surface) = p.surface.as_ref() {
                            surface.hide();
                            surface.view.reparent(home).log_err();
                        }
                        p.floating = None;
                        cx.notify();
                    })
                    .ok();
                true
            });
            cx.new(|_| Floating {
                home,
                live: None,
                surface: None,
                raster: None,
            })
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if this.upgrade().is_none() {
                if let Ok(h) = result {
                    h.update(cx, |_, w, _| w.remove_window()).ok();
                }
                return;
            }
            this.update(cx, |p, cx| {
                p.moving = false;
                if let Some(handle) = result.log_err() {
                    let moved = handle
                        .update(cx, |f, w, cx| {
                            f.raster = p.raster.clone();
                            f.live = p.live.clone();
                            cx.notify();
                            if let Some(surface) = p.surface.clone() {
                                surface.hide();
                                surface.view.reparent(hwnd(w)?)?;
                                f.surface = Some(surface);
                                cx.notify();
                            }
                            anyhow::Ok(())
                        })
                        .and_then(|r| r)
                        .log_err();
                    if moved.is_some() {
                        p.floating = Some(handle);
                    } else {
                        handle.update(cx, |_, w, _| w.remove_window()).ok();
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn root_editor(&self, cx: &App) -> Option<Entity<Editor>> {
        self.workspace
            .upgrade()?
            .read(cx)
            .items_of_type::<Editor>(cx)
            .find(|e| source(e, cx).as_ref() == Some(&self.root))
    }
    fn tool(&mut self, kind: &'static str, win: &mut Window, cx: &mut Context<Self>) {
        let editor = if matches!(kind, "outline" | "export-pdf") {
            self.root_editor(cx)
        } else {
            self.editor.upgrade()
        };
        if let (Some(ws), Some(editor)) = (self.workspace.upgrade(), editor) {
            win.focus(&editor.focus_handle(cx), cx);
            cx.defer_in(win, move |_, win, cx| {
                ws.update(cx, |ws, cx| run_editor_tool(ws, editor, kind, win, cx))
            });
        }
    }
    fn tools(&self, cx: &Context<Self>) -> impl IntoElement {
        let mut row = h_flex().flex_wrap().w_full().px_2().py_1().gap_1();
        for (mode, name) in [
            (Mode::Live, "Live"),
            (Mode::Pdf, "PDF"),
            (Mode::Edit, "Edit PDF"),
            (Mode::Draft, "Draft"),
        ] {
            if (mode == Mode::Edit && !self.features[0])
                || (mode == Mode::Draft && !self.features[1])
            {
                continue;
            }
            row = row.child(
                Button::new(name, name)
                    .toggle_state(self.mode == mode)
                    .on_click(cx.listener(move |p, _, w, cx| p.switch(mode, w, cx))),
            );
        }
        if self.mode == Mode::Live {
            row = row
                .child(
                    Button::new(
                        "follow",
                        if self.follow {
                            "Follow: On"
                        } else {
                            "Follow: Off"
                        },
                    )
                    .toggle_state(self.follow)
                    .on_click(cx.listener(|p, _, _, cx| p.toggle(cx))),
                )
                .child(Button::new("out", "−").on_click(cx.listener(|p, _, _, cx| p.zoom(-1, cx))))
                .child(Button::new("in", "+").on_click(cx.listener(|p, _, _, cx| p.zoom(1, cx))));
        }
        if matches!(self.mode, Mode::Pdf | Mode::Edit) {
            row = row.child(
                Button::new("export-pdf", "Save PDF")
                    .disabled(self.pdf_job.is_some() || self.failed)
                    .on_click(cx.listener(|p, _, win, cx| p.tool("export-pdf", win, cx))),
            );
        }
        row = row
            .child(
                Button::new(
                    "pop",
                    if self.floating.is_some() {
                        "Dock"
                    } else {
                        "Window"
                    },
                )
                .on_click(cx.listener(|p, _, win, cx| p.float(win, cx))),
            )
            .child(
                Button::new("more-tools", "Tools")
                    .toggle_state(self.more_tools)
                    .on_click(cx.listener(|p, _, _, cx| {
                        p.more_tools = !p.more_tools;
                        cx.notify();
                    })),
            );
        if self.failed {
            row = row.child(
                Button::new("retry", "Retry")
                    .on_click(cx.listener(|p, _, win, cx| p.restart(win, cx))),
            );
        }
        if self.mode == Mode::Page {
            row = row
                .child(
                    Button::new("prev-page", "‹")
                        .disabled(self.page <= 1)
                        .on_click(cx.listener(|p, _, win, cx| p.turn_page(-1, win, cx))),
                )
                .child(
                    div()
                        .text_sm()
                        .child(format!("{} / {}", self.page, self.pages)),
                )
                .child(
                    Button::new("next-page", "›")
                        .disabled(self.page >= self.pages)
                        .on_click(cx.listener(|p, _, win, cx| p.turn_page(1, win, cx))),
                );
        }
        row
    }
    fn extra_tools(&self, cx: &Context<Self>) -> impl IntoElement {
        let mut row = h_flex().flex_wrap().w_full().px_2().pb_1().gap_1().child(
            Button::new("refresh", "Refresh")
                .on_click(cx.listener(|p, _, win, cx| p.restart(win, cx))),
        );
        if self.mode == Mode::Live {
            row = row.child(
                Button::new(
                    "renderer",
                    if self.web {
                        "Native preview"
                    } else {
                        "Web preview"
                    },
                )
                .on_click(cx.listener(|p, _, w, cx| p.toggle_renderer(w, cx))),
            );
        }
        if self.features[2] || self.light.is_some() {
            row = row.child(
                Button::new(
                    "low-memory",
                    if self.light.is_some() {
                        "Low RAM: On"
                    } else {
                        "Low RAM"
                    },
                )
                .toggle_state(self.light.is_some())
                .on_click(cx.listener(|p, _, w, cx| p.toggle_light(w, cx))),
            );
        }
        for (kind, label) in [
            ("table", "Table"),
            ("image", "Image"),
            ("outline", "Outline"),
        ] {
            row = row.child(
                Button::new(kind, label)
                    .on_click(cx.listener(move |p, _, w, cx| p.tool(kind, w, cx))),
            );
        }
        row
    }
    fn turn_page(&mut self, direction: i32, win: &mut Window, cx: &mut Context<Self>) {
        let page = self
            .page
            .saturating_add_signed(direction)
            .clamp(1, self.pages);
        if self.page != page {
            self.page = page;
            self.compile_pdf(win, false, cx);
        }
    }
    fn resume(&mut self, cx: &mut App) {
        let Some(registration) = self.light.take() else {
            return;
        };
        let project = self.project.clone();
        let buffer = self.root.clone();
        cx.defer(move |cx| {
            project.update(cx, |project, cx| {
                // Restart only Tinymist. The editor clears its registrations on
                // LanguageServerRemoved, including those for hidden chapters.
                let mut buffers = project
                    .opened_buffers(cx)
                    .into_iter()
                    .filter(|b| {
                        path_of(b, cx).is_some()
                            && b.read(cx).file().map(|f| f.worktree_id(cx))
                                == buffer.read(cx).file().map(|f| f.worktree_id(cx))
                    })
                    .collect::<Vec<_>>();
                if !buffers.contains(&buffer) {
                    buffers.push(buffer.clone());
                }
                let name = LanguageServerName::new_static("tinymist");
                if project
                    .language_server_id_for_name(buffer.read(cx), &name, cx)
                    .is_none()
                {
                    project.restart_language_servers_for_buffers(
                        buffers,
                        [lsp::LanguageServerSelector::Name(name)]
                            .into_iter()
                            .collect(),
                        cx,
                    );
                }
            });
            // The restart runs asynchronously and ignores buffers that are
            // no longer registered. Keep the root alive until Zed assigns a server.
            cx.spawn(async move |cx| {
                let _registration = registration;
                for _ in 0..80 {
                    cx.background_executor()
                        .timer(Duration::from_millis(250))
                        .await;
                    if cx.update(|cx| {
                        project
                            .read(cx)
                            .language_server_id_for_name(
                                buffer.read(cx),
                                &LanguageServerName::new_static("tinymist"),
                                cx,
                            )
                            .is_some()
                    }) {
                        break;
                    }
                }
            })
            .detach();
        });
    }
    fn toggle_light(&mut self, win: &mut Window, cx: &mut Context<Self>) {
        if !self.features[2] && self.light.is_none() {
            return;
        }
        if self.light.is_some() {
            self.switch(Mode::Live, win, cx);
            return;
        }
        let Some((server, _)) = self.lookup(cx) else {
            self.pdf_note = Some("Wait for Tinymist, then retry.".into());
            cx.notify();
            return;
        };
        let id = server.server_id();
        self.light = Some(self.project.update(cx, |project, cx| {
            project.register_buffer_with_language_servers(&self.root, cx)
        }));
        self.switch(Mode::Page, win, cx);
        self.project.update(cx, |project, cx| {
            project.stop_language_servers_for_buffers(
                Vec::new(),
                [lsp::LanguageServerSelector::Id(id)].into_iter().collect(),
                cx,
            );
        });
        self.pdf_note = Some("Low RAM · save to update · Live restores Tinymist".into());
        cx.notify();
    }
    fn switch(&mut self, mode: Mode, win: &mut Window, cx: &mut Context<Self>) {
        if (mode == Mode::Edit && !self.features[0]) || (mode == Mode::Draft && !self.features[1]) {
            return;
        }
        if mode == self.mode {
            return;
        }
        if self.mode == Mode::Page || mode == Mode::Page {
            self.stop(cx);
            if mode != Mode::Page {
                self.resume(cx);
            }
        }
        if mode == Mode::Edit {
            self.page = 1;
        }
        self.clear_live(cx);
        self.mode = mode;
        self.generation = 0;
        self.pdf_note = None;
        self.pdf_pending = false;
        self.failed = false;
        if mode == Mode::Live {
            self.pdf_job = None;
            self.restart(win, cx);
        } else {
            self.sync_task = None;
            if let Some(session) = self.session.take() {
                session.stop(cx);
            }
            self.compile_pdf(win, false, cx);
        }
        cx.notify();
    }
    fn compile_pdf(&mut self, win: &mut Window, force: bool, cx: &mut Context<Self>) {
        if self.mode == Mode::Live {
            return;
        }
        if self.pdf_job.is_some() {
            self.pdf_pending = true;
            return;
        }
        let Some(path) = path_of(&self.root, cx) else {
            return;
        };
        let root = match workspace_root(&self.project, &path, cx) {
            Ok(root) => root,
            Err(e) => {
                self.pdf_note = Some(e.to_string().into());
                cx.notify();
                return;
            }
        };
        let mode = self.mode;
        let page = self.page;
        let kind = match mode {
            Mode::Edit => "edit-pdf".to_owned(),
            Mode::Draft => "draft".to_owned(),
            Mode::Page => format!("page-{page}"),
            _ => "pdf".to_owned(),
        };
        self.pdf_note = Some("Compiling saved files…".into());
        let owner = Window::window_handle(win);
        self.pdf_job = Some(cx.spawn_in(win, async move |this, cx| {
            let result = run_tool(&kind, &path, &root, force).await;
            let skip = this
                .update_in(cx, |p, win, cx| {
                    if p.mode == Mode::Live {
                        return true;
                    }
                    if p.pdf_pending
                        || p.mode != mode
                        || p.page != page
                        || path_of(&p.root, cx).as_ref() != Some(&path)
                    {
                        p.pdf_pending = false;
                        p.pdf_job = None;
                        p.compile_pdf(win, true, cx);
                        return true;
                    }
                    false
                })
                .unwrap_or(true);
            if skip {
                return;
            }
            let result = result.and_then(|out| {
                if mode == Mode::Page {
                    let (file, index, total): (PathBuf, u32, u32) = serde_json::from_str(&out)?;
                    ensure!(
                        file.is_absolute()
                            && file.extension().is_some_and(|t| t == "png")
                            && index > 0
                            && index <= total,
                        "Invalid preview page"
                    );
                    return Ok(PrintedOutput::Page(file, index, total));
                }
                let (file, stamp): (PathBuf, String) = if mode == Mode::Edit {
                    serde_json::from_str(&out)?
                } else {
                    (PathBuf::from(out.trim()), String::new())
                };
                ensure!(
                    file.is_absolute() && file.extension().is_some_and(|t| t == "pdf"),
                    "Invalid PDF output"
                );
                let url = url::Url::from_file_path(&file)
                    .map_err(|_| anyhow::anyhow!("Invalid PDF path"))?;
                let handle = owner
                    .update(cx, |_, win, _| {
                        HasWindowHandle::window_handle(win).ok().map(|h| h.as_raw())
                    })?
                    .context("Window closed")?;
                if mode == Mode::Edit {
                    let (surface, rx) = Surface::editable(handle, file, page)?;
                    return Ok(PrintedOutput::Editable(surface, rx, stamp));
                }
                Surface::at_url(
                    handle,
                    url.to_string(),
                    Arc::new(AtomicBool::new(false)),
                    true,
                )
                .map(PrintedOutput::Pdf)
            });
            this.update_in(cx, |p, win, cx| {
                p.pdf_job = None;
                if p.mode == Mode::Live {
                    return;
                }
                if p.pdf_pending
                    || p.mode != mode
                    || p.page != page
                    || path_of(&p.root, cx).as_ref() != Some(&path)
                {
                    p.pdf_pending = false;
                    p.compile_pdf(win, true, cx);
                    return;
                }
                match result {
                    Ok(PrintedOutput::Page(file, index, total)) => {
                        p.failed = false;
                        p.mount_page(file, index, total, cx);
                        p.pdf_note =
                            Some("Low RAM · save to update · Live restores Tinymist".into());
                    }
                    Ok(PrintedOutput::Editable(surface, rx, stamp)) => {
                        p.failed = false;
                        p.mount(surface, cx);
                        p.pdf_note = None;
                        p.listen_pdf(rx, path, root, stamp, win, cx);
                    }
                    Ok(PrintedOutput::Pdf(surface)) => {
                        p.failed = false;
                        p.mount(surface, cx);
                        let note = if mode == Mode::Draft {
                            "Draft · placeholders"
                        } else {
                            "PDF · Ctrl+F"
                        };
                        p.pdf_note = Some(format!("{note} · updates on save").into());
                    }
                    Err(e) => {
                        p.failed = true;
                        let msg = e.to_string();
                        let hint = if p.surface.is_some() || p.raster.is_some() {
                            "Last preview kept"
                        } else {
                            "Preview failed"
                        };
                        p.pdf_note = Some(
                            format!(
                                "{hint} · {}",
                                msg.lines()
                                    .take(3)
                                    .collect::<Vec<_>>()
                                    .join(" ")
                                    .chars()
                                    .take(210)
                                    .collect::<String>()
                            )
                            .into(),
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }
}
