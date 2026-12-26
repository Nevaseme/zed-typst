// SPDX-License-Identifier: GPL-3.0-or-later
// PDF.js is only loaded for Edit. Keep its origin separate from live preview.
#[path = "pdf_source.rs"]
mod pdf_source;

impl Surface {
    fn editable(
        handle: RawWindowHandle,
        pdf: PathBuf,
        page: u32,
    ) -> Result<(Self, smol::channel::Receiver<String>)> {
        use std::borrow::Cow;
        use wry::http::Response;
        let dir = application_dir()?.join("pdfjs");
        let assets = preview_assets()?;
        ensure!(
            assets.join("pdf_edit.html").is_file() && assets.join("pdf_edit.js").is_file(),
            "PDF editing files are missing. Reinstall Zed Typst."
        );
        ensure!(
            dir.join("pdf.min.mjs").is_file() && dir.join("pdf.worker.min.mjs").is_file(),
            "PDF.js is missing. Reinstall Zed Typst."
        );
        let cache =
            PathBuf::from(std::env::var_os("LOCALAPPDATA").context("Missing LOCALAPPDATA")?)
                .join("ZedTypstLive")
                .join("PdfEdit");
        std::fs::create_dir_all(&cache)?;
        let mut context = wry::WebContext::new(Some(cache));
        let (tx, rx) = smol::channel::bounded(4);
        let url = format!("http://zededit.localhost/index.html?{page}");
        let allowed = url.clone();
        let view = wry::WebViewBuilder::new_with_web_context(&mut context)
            .with_visible(false)
            .with_focused(false)
            .with_devtools(false)
            .with_clipboard(false)
            .with_navigation_handler(move |target| target == allowed || target == "about:blank")
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_ipc_handler(move |request| {
                if request.body().len() <= 16384 {
                    let _ = tx.try_send(request.into_body());
                }
            })
            .with_asynchronous_custom_protocol("zededit".into(), move |_, req, responder| {
                // Fixed resources only. Never turn a URL into a filesystem path.
                let path = req.uri().path().to_owned();
                let pdf = pdf.clone();
                let dir = dir.clone();
                let assets = assets.clone();
                std::thread::spawn(move || {
                    let read = |path: PathBuf| std::fs::read(path).ok().map(Cow::Owned);
                    let (kind, bytes): (&str, Option<Cow<'static, [u8]>>) = match path.as_str() {
                        "/index.html" => (
                            "text/html; charset=utf-8",
                            read(assets.join("pdf_edit.html")),
                        ),
                        "/edit.js" => (
                            "text/javascript; charset=utf-8",
                            read(assets.join("pdf_edit.js")),
                        ),
                        "/pdf.min.mjs" => ("text/javascript", read(dir.join("pdf.min.mjs"))),
                        "/pdf.worker.min.mjs" => {
                            ("text/javascript", read(dir.join("pdf.worker.min.mjs")))
                        }
                        "/paper.pdf" => ("application/pdf", read(pdf)),
                        _ => ("text/plain", None),
                    };
                    responder.respond(
                        Response::builder()
                            .status(if bytes.is_some() { 200 } else { 404 })
                            .header("Content-Type", kind)
                            .header("Cache-Control", "no-store")
                            .header("X-Content-Type-Options", "nosniff")
                            .body(bytes.unwrap_or_default())
                            .unwrap(),
                    );
                });
            })
            .with_url(&url)
            .build_as_child(&Parent(handle))?;
        Ok((
            Self {
                view,
                bounds: Cell::new(None),
                clicked: Rc::new(Cell::new(None)),
            },
            rx,
        ))
    }
}

struct PdfSession {
    owner: WeakEntity<Preview>,
    surface: std::rc::Weak<Surface>,
    path: PathBuf,
    root: PathBuf,
    stamp: String,
}

impl PdfSession {
    fn current(&self, p: &Preview, cx: &mut App) -> Result<()> {
        ensure!(
            p.mode == Mode::Edit
                && !p.failed
                && p.pdf_job.is_none()
                && path_of(&p.root, cx).as_ref() == Some(&self.path)
                && p.surface
                    .as_ref()
                    .is_some_and(|s| self.surface.ptr_eq(&Rc::downgrade(s)))
                && workspace_root(&p.project, &self.path, cx)? == self.root,
            "PDF が変わりました。再読み込みしてください。"
        );
        Ok(())
    }

    async fn change(
        &self,
        page: u32,
        old: String,
        new: Option<String>,
        line_hint: Option<String>,
        equation: Option<u32>,
        cx: &mut gpui::AsyncWindowContext,
    ) -> Result<(String, String)> {
        let ws = self.owner.update(cx, |p, cx| {
            self.current(p, cx)?;
            p.workspace.upgrade().context("Workspace closed")
        })??;
        let index = run_tool("pdf-sources", &self.path, &self.root, false).await?;
        let (stamp, files): (String, Vec<PathBuf>) = serde_json::from_str(&index)?;
        ensure!(
            stamp == self.stamp,
            "原稿が変更されています。Refresh を押してください。"
        );
        let replacement = new.clone();
        let root = self.root.clone();
        let target = cx
            .background_spawn(async move {
                let mut sources = Vec::new();
                let mut bytes = 0u64;
                for file in files {
                    ensure!(
                        file.starts_with(&root)
                            && file
                                .extension()
                                .is_some_and(|e| e.eq_ignore_ascii_case("typ")),
                        "Unexpected PDF source"
                    );
                    bytes += std::fs::metadata(&file)?.len();
                    ensure!(bytes <= 32 * 1024 * 1024, "原稿が大きすぎます。");
                    let raw = std::fs::read_to_string(&file)?;
                    sources.push((
                        file,
                        raw.trim_start_matches('\u{feff}').replace("\r\n", "\n"),
                    ));
                }
                if let Some(number) = equation {
                    return pdf_source::locate_equation(sources, number, replacement.as_deref());
                }
                pdf_source::locate_with_line(
                    sources,
                    &old,
                    line_hint.as_deref(),
                    replacement.as_deref(),
                )
            })
            .await?;
        let file = target.file.clone();
        let literal = target.source[target.span.clone()].to_owned();
        self.owner.update(cx, |p, cx| self.current(p, cx))??;
        let item = ws
            .update_in(cx, |ws, win, cx| {
                ws.open_abs_path(file, Default::default(), win, cx)
            })?
            .await?;
        let ed = item.downcast::<Editor>().context("原稿を開けません。")?;
        let line = target.source[..target.span.start].matches('\n').count() + 1;
        let mut label = format!(
            "{}  L{line}",
            target
                .file
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
        );
        if let Some(number) = equation {
            label = format!("式（{number}） · {label}");
        }
        let save = self.owner.update_in(cx, |p, win, cx| {
            self.current(p, cx)?;
            let buffer = source(&ed, cx).context("Typst 原稿を確認できません。")?;
            let b = buffer.read(cx);
            ensure!(
                path_of(&buffer, cx).as_ref() == Some(&target.file)
                    && !b.is_dirty()
                    && !b.has_conflict()
                    && !b.read_only()
                    && !ed.read(cx).read_only(cx)
                    && b.text() == target.source,
                "原稿に未保存の変更があるか、読み取り専用です。原稿を確認してください。"
            );
            p.page = page.clamp(1, 100000);
            p.watch(&ed, win, cx);
            ed.update(cx, |ed, cx| {
                ed.change_selections(
                    SelectionEffects::scroll(Autoscroll::center()),
                    win,
                    cx,
                    |s| {
                        s.select_ranges(vec![
                            editor::MultiBufferOffset(target.span.start)
                                ..editor::MultiBufferOffset(target.span.end),
                        ])
                    },
                );
            });
            let Some(new) = new else {
                return anyhow::Ok(None);
            };
            buffer.update(cx, |b, cx| b.edit([(target.span, new)], None, cx));
            let task = ed.update(cx, |ed, cx| {
                ed.save(
                    workspace::item::SaveOptions {
                        format: false,
                        ..Default::default()
                    },
                    p.project.clone(),
                    win,
                    cx,
                )
            });
            Ok(Some(task))
        })??;
        if let Some(task) = save {
            task.await?;
        }
        Ok((label, literal))
    }
}

impl Preview {
    fn listen_pdf(
        &self,
        rx: smol::channel::Receiver<String>,
        path: PathBuf,
        root: PathBuf,
        stamp: String,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(surface) = self.surface.as_ref().map(Rc::downgrade) else {
            return;
        };
        cx.spawn_in(win, async move |owner, cx| {
            let session = PdfSession {
                owner,
                surface,
                path,
                root,
                stamp,
            };
            let mut checked = None;
            while let Ok(message) = rx.recv().await {
                let Ok((id, page, old, new, line, equation)) = serde_json::from_str::<(
                    u32,
                    u32,
                    String,
                    Option<String>,
                    Option<String>,
                    Option<u32>,
                )>(&message) else {
                    continue;
                };
                let applying = new.is_some();
                let result = if applying
                    && checked.as_ref() != Some(&(page, old.clone(), line.clone(), equation))
                {
                    Err(anyhow::anyhow!("本文をもう一度選択してください。"))
                } else {
                    session
                        .change(page, old, new, line.clone(), equation, cx)
                        .await
                };
                let Ok(Some(view)) = session.owner.update(cx, |p, _| {
                    p.surface
                        .as_ref()
                        .filter(|s| session.surface.ptr_eq(&Rc::downgrade(s)))
                        .cloned()
                }) else {
                    break;
                };
                let (ok, note, literal) = match result {
                    Ok((label, literal)) => {
                        if !applying {
                            checked = Some((page, literal.clone(), line, equation));
                        }
                        (true, label, Some(literal))
                    }
                    Err(e) => {
                        if !applying {
                            checked = None;
                        }
                        (false, e.to_string(), None)
                    }
                };
                let reply = serde_json::to_string(&(id, ok, note, literal)).unwrap();
                view.view
                    .evaluate_script(&format!("window.pdfReply?.(...{reply})"))
                    .log_err();
                if applying && ok {
                    break;
                }
            }
        })
        .detach();
    }
}
