// SPDX-License-Identifier: GPL-3.0-or-later
#[path = "pdf_source.rs"]
mod pdf_source;

struct PdfSession {
    owner: WeakEntity<Preview>,
    surface: WeakEntity<Live>,
    path: PathBuf,
    root: PathBuf,
    stamp: String,
}

impl PdfSession {
    // Use the same Tinymist preview as Live. A direct Edit PDF launch may
    // have reached us before Live started, so initialize lazily in that case.
    async fn point(
        &self,
        page: u32,
        (x, y): (f32, f32),
        cx: &mut gpui::AsyncWindowContext,
    ) -> Result<Option<pdf_source::SourcePoint>> {
        use async_tungstenite::tungstenite::Message;
        use futures::FutureExt as _;
        let (server, port) = self.owner.update(cx, |p, cx| {
            self.current(p, cx)?;
            ensure!(
                !p.root.read(cx).is_dirty(),
                "Save the manuscript before editing its PDF."
            );
            Ok::<_, anyhow::Error>((
                p.lookup(cx).map(|(s, _)| s),
                p.session.as_ref().map(|_| p.mapping_port),
            ))
        })??;
        let Some(server) = server else {
            return Ok(None);
        };
        let starting = port.is_none();
        let port = if let Some(port) = port {
            port
        } else {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let session = Session {
                server,
                id: format!(
                    "zed-edit-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ),
            };
            let port = session.start(self.path.clone()).await?;
            let installed = self
                .owner
                .update(cx, |p, cx| {
                    if self.current(p, cx).is_err() || p.session.is_some() {
                        return false;
                    }
                    p.session = Some(session.clone());
                    p.mapping_port = port;
                    true
                })
                .unwrap_or(false);
            if !installed {
                let _ = command(
                    &session.server,
                    "tinymist.doKillPreview",
                    vec![json!(session.id)],
                )
                .await;
                anyhow::bail!("The preview changed. Select the text again.")
            }
            port
        };
        let mut socket = live_preview::connect(port).await?;
        if starting {
            // A new data-plane socket can accept src-point before the
            // compiler has a document. Tinymist drops that request silently.
            // Only a cold Edit PDF launch needs this initial frame.
            let ready = async {
                socket.send(Message::Text("current".into())).await?;
                while let Some(packet) = futures::StreamExt::next(&mut socket).await {
                    let packet = packet?;
                    ensure!(!packet.is_close(), "Preview closed");
                    let raw = packet.into_data();
                    if raw.starts_with(b"diff-v1,") || raw.starts_with(b"new,") {
                        return anyhow::Ok(());
                    }
                }
                anyhow::bail!("Preview disconnected")
            };
            futures::select_biased! {
                result = ready.fuse() => result?,
                _ = smol::Timer::after(Duration::from_secs(5)).fuse() =>
                    anyhow::bail!("Tinymist is still preparing the document. Select the text again.")
            }
        }
        let (tx, rx) = smol::channel::bounded(1);
        // Zed handles window/showDocument in the active pane. Activate the
        // source pane before sending the point, not the PDF tab.
        let (workspace, editor) = self.owner.update(cx, |p, cx| {
            self.current(p, cx)?;
            let ws = p.workspace.upgrade().context("Workspace closed")?;
            let ed = p
                .root_editor(cx)
                .or_else(|| p.editor.upgrade())
                .context("Open the source first.")?;
            p.mapping_reply = Some(tx);
            anyhow::Ok((ws, ed))
        })??;
        workspace.update_in(cx, |ws, win, cx| {
            ws.activate_item(&editor, true, true, win, cx)
        })?;
        let position = json!({"page_no":page,"x":x,"y":y});
        let response = async {
            socket
                .send(Message::Text(format!("src-point {position}").into()))
                .await?;
            let result = futures::select_biased! {
                v=rx.recv().fuse()=>v.ok(),
                _=smol::Timer::after(Duration::from_millis(800)).fuse()=>None
            };
            anyhow::Ok(result)
        }
        .await;
        self.owner.update(cx, |p, _| {
            if p.live
                .as_ref()
                .is_some_and(|l| l.entity_id() == self.surface.entity_id())
            {
                p.mapping_reply = None;
            }
        })?;
        let point = response?.context(
            "Tinymist could not identify this text. Select a shorter phrase or edit the source.",
        )?;
        log::debug!("PDF source mapping page={page} resolved=true");
        Ok(Some(point))
    }

    fn current(&self, p: &Preview, cx: &mut App) -> Result<()> {
        ensure!(
            p.mode == Mode::Edit
                && !p.failed
                && p.pdf_job.is_none()
                && path_of(&p.root, cx).as_ref() == Some(&self.path)
                && p.live
                    .as_ref()
                    .is_some_and(|s| self.surface.entity_id() == s.entity_id())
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
        anchor: Option<pdf_source::SourcePoint>,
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
        // Tinymist sees unsaved chapters. Their layout can move the point
        // onto a different copy of the same text in the saved PDF.
        let dirty = ws.update(cx, |ws, cx| {
            ws.items_of_type::<Editor>(cx)
                .filter_map(|e| source(&e, cx))
                .any(|buffer| {
                    buffer.read(cx).is_dirty()
                        && path_of(&buffer, cx).is_some_and(|p| files.contains(&p))
                })
        });
        ensure!(
            !dirty,
            "Save all chapters and refresh the PDF before editing."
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
                if let Some(anchor) = anchor {
                    return pdf_source::locate_mapped(
                        sources,
                        &old,
                        &anchor,
                        replacement.as_deref(),
                    );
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
        // Clicking the preview makes its pane active. Opening a file in the
        // default pane would replace the preview before its input can focus.
        let (pane, path) = self.owner.update(cx, |p, cx| {
            self.current(p, cx)?;
            let editor = p
                .root_editor(cx)
                .or_else(|| p.editor.upgrade())
                .context("原稿を開いてからもう一度お試しください。")?;
            let pane = ws
                .read(cx)
                .pane_for_item_id(editor.entity_id())
                .context("原稿のペインが見つかりません。")?;
            ensure!(
                ws.read(cx)
                    .pane_for_item_id(self.owner.entity_id())
                    .is_none_or(|v| v != pane),
                "原稿とプレビューを別のペインに開いてください。"
            );
            let path = p
                .project
                .read(cx)
                .project_path_for_absolute_path(&file, cx)
                .context("原稿を開けません。")?;
            anyhow::Ok((pane, path))
        })??;
        let item = ws
            .update_in(cx, |ws, win, cx| {
                ws.open_path(path, Some(pane.downgrade()), false, win, cx)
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
        let Some(surface) = self.live.as_ref().map(|v| v.downgrade()) else {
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
            let mut anchor = None;
            while let Ok(message) = rx.recv().await {
                let Ok((id, page, old, new, line, equation, position)) =
                    serde_json::from_str::<(
                        u32,
                        u32,
                        String,
                        Option<String>,
                        Option<String>,
                        Option<u32>,
                        (f32, f32),
                    )>(&message)
                else {
                    continue;
                };
                let applying = new.is_some();
                let result = async {
                    if applying
                        && checked.as_ref() != Some(&(page, old.clone(), line.clone(), equation))
                    {
                        anyhow::bail!("本文をもう一度選択してください。");
                    }
                    if !applying {
                        anchor = if equation.is_none() {
                            session.point(page, position, cx).await?
                        } else {
                            None
                        };
                    }
                    session
                        .change(page, old, new, line.clone(), equation, anchor.clone(), cx)
                        .await
                }
                .await;
                let Ok(Some(view)) = session.owner.update(cx, |p, _| {
                    p.live
                        .as_ref()
                        .filter(|s| session.surface.entity_id() == s.entity_id())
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
                view.update(cx, |v, cx| v.reply(id, ok, note, literal, cx));
                if applying && ok {
                    break;
                }
            }
        })
        .detach();
    }
}
