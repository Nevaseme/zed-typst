// SPDX-License-Identifier: GPL-3.0-or-later
// A page uses PDF points in the same top-left coordinate system as Live.
// The helper returns a length-prefixed text map and, only for saved pages,
// a BGRA bitmap. No DLL is loaded into Zed or the Manager.
type Glyph = (u32, f32, f32, f32, f32);
type Destination = (f32, f32, f32, f32, String);
struct Paper {
    text: Vec<Glyph>,
    links: Vec<Destination>,
}
type Hit = (usize, usize, usize, f32, f32);

async fn pdf_worker(
    file: &std::path::Path,
    index: usize,
    width: u32,
    input: Option<Vec<u8>>,
    search: bool,
) -> Result<Vec<u8>> {
    use smol::io::AsyncWriteExt;
    use std::process::Stdio;
    let exe = application_dir()?.join("TypstTools.exe");
    let mut child = util::command::new_command(&exe)
        .current_dir(exe.parent().context("No app folder")?)
        .arg(if search { "pdf-search" } else { "pdf-frame" })
        .arg(file)
        .arg(index.to_string())
        .arg(width.to_string())
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stream) = child.stdin.take()
        && let Some(bytes) = input
    {
        stream
            .write_all(&(bytes.len() as u32).to_le_bytes())
            .await?;
        stream.write_all(&bytes).await?;
    }
    let out = child.output().await?;
    ensure!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(out.stdout)
}

fn decode_page(bytes: &[u8]) -> Result<(usize, pages::PageSize, Paper, &[u8])> {
    let n = u32::from_le_bytes(bytes.get(..4).context("Missing PDF header")?.try_into()?) as usize;
    ensure!(
        n <= 16 * 1024 * 1024 && bytes.len() >= 4 + n,
        "Invalid PDF header"
    );
    let (count, w, h, text, links): (usize, f32, f32, Vec<Glyph>, Vec<Destination>) =
        serde_json::from_slice(&bytes[4..4 + n])?;
    ensure!(
        count > 0 && count <= MAX_PAGES && w > 0. && h > 0. && w.is_finite() && h.is_finite(),
        "Invalid PDF page"
    );
    Ok((
        count,
        pages::PageSize { w, h },
        Paper { text, links },
        &bytes[4 + n..],
    ))
}

async fn saved_page(path: PathBuf, index: usize, width: u32) -> Result<Rendered> {
    let bytes = pdf_worker(&path, index, width, None, false).await?;
    let (count, size, paper, data) = decode_page(&bytes)?;
    let stride = width as usize * 4;
    ensure!(
        stride > 0
            && !data.is_empty()
            && data.len() % stride == 0
            && data.len() <= 64 * 1024 * 1024,
        "Invalid PDF bitmap"
    );
    let height = data.len() / stride;
    let pixels = image::RgbaImage::from_raw(width, height as u32, data.to_vec())
        .context("Invalid PDF pixels")?;
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
    let strips = vec![pages::Strip {
        rows: 0..height,
        image,
    }];
    log::debug!("PDF rendered page {}/{} width={width}", index + 1, count);
    Ok((count, 0, Some((size, strips)), None, Some(paper)))
}

async fn live_text(server: Arc<LanguageServer>, source: PathBuf, index: usize) -> Result<Paper> {
    use base64::Engine as _;
    let mut value = command(
        &server,
        "tinymist.exportPdf",
        vec![json!(source), json!({}), json!({"write":false})],
    )
    .await?
    .context("No compiled PDF")?;
    let Value::String(data) = value["data"].take() else {
        anyhow::bail!("No in-memory PDF")
    };
    ensure!(
        data.len() <= 128 * 1024 * 1024,
        "Document too large for Live selection"
    );
    let bytes = base64::engine::general_purpose::STANDARD.decode(&data)?;
    drop(data);
    let result = pdf_worker(std::path::Path::new("-"), index, 0, Some(bytes), false).await?;
    Ok(decode_page(&result)?.2)
}

impl Paper {
    fn nearest(&self, x: f32, y: f32) -> Option<usize> {
        self.text
            .iter()
            .enumerate()
            .filter(|(_, g)| g.0 > 32)
            .map(|(i, g)| {
                let dx = (g.1 - x).max(x - g.3).max(0.);
                let dy = (g.2 - y).max(y - g.4).max(0.);
                (i, dx * dx + dy * dy * 6.)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, dist)| *dist < 1600.)
            .map(|p| p.0)
    }
    fn string(&self, from: usize, to: usize) -> String {
        let units = self.text[from..to]
            .iter()
            .flat_map(|g| {
                let mut pair = [0u16; 2];
                if g.0 <= 65535 {
                    pair[0] = g.0 as u16;
                } else if let Some(c) = char::from_u32(g.0) {
                    c.encode_utf16(&mut pair);
                }
                pair
            })
            .filter(|v| *v != 0)
            .collect::<Vec<_>>();
        String::from_utf16_lossy(&units)
    }
    fn line(&self, i: usize) -> (usize, usize) {
        let mut l = i;
        let mut r = i + 1;
        let anchor = self.text[i];
        let same = |g: Glyph| {
            g.0 != 10 && (g.0 == 32 || ((anchor.2 + anchor.4) - (g.2 + g.4)).abs() < 16.)
        };
        while l > 0 && same(self.text[l - 1]) {
            l -= 1;
        }
        while r < self.text.len() && same(self.text[r]) {
            r += 1;
        }
        (l, r)
    }
    fn equation(&self, i: usize, width: f32) -> Option<u32> {
        let g = self.text[i];
        let mut digits = String::new();
        for a in self
            .text
            .iter()
            .filter(|a| a.1 > width * 0.7 && ((a.2 + a.4) - (g.2 + g.4)).abs() < 20.)
        {
            if let Some(c) = char::from_u32(a.0)
                && !c.is_whitespace()
            {
                digits.push(c);
            }
        }
        let body = digits.strip_suffix([')', '）'])?;
        let number = body.rsplit_once(['(', '（'])?.1.parse().ok()?;
        let left = self
            .text
            .iter()
            .filter(|a| a.0 > 32 && ((a.2 + a.4) - (g.2 + g.4)).abs() < 17.)
            .map(|a| a.1)
            .fold(width, f32::min);
        (left > width * 0.19 && left < width * 0.65).then_some(number)
    }
}

struct Correction {
    page: usize,
    old: String,
    line: Option<String>,
    equation: Option<u32>,
    fallback: Option<String>,
}
#[derive(Default)]
struct Find {
    query: String,
    hits: Vec<Hit>,
    index: usize,
}
struct Reading {
    focus: FocusHandle,
    anchor: Option<(usize, f32, f32)>,
    selection: Option<(usize, usize, usize)>,
    target: Option<(usize, f32, f32, f32, f32, bool, bool)>,
    loading: Option<Task<()>>,
    want_copy: bool,
    edit: Option<smol::channel::Sender<String>>,
    pending: Option<Correction>,
    serial: u32,
    field: Option<Entity<Editor>>,
    initial: Option<String>,
    message: Option<SharedString>,
    find: Option<Find>,
    saving: bool,
}
impl Reading {
    fn new(edit: Option<smol::channel::Sender<String>>, cx: &mut Context<Live>) -> Self {
        Self {
            focus: cx.focus_handle(),
            anchor: None,
            selection: None,
            target: None,
            loading: None,
            want_copy: false,
            edit,
            pending: None,
            serial: 0,
            field: None,
            initial: None,
            message: None,
            find: None,
            saving: false,
        }
    }
    fn invalidate(&mut self) {
        self.anchor = None;
        self.selection = None;
        self.loading = None;
        self.target = None;
        self.want_copy = false;
    }
    fn dismiss(&mut self) {
        self.invalidate();
        self.field = None;
        self.initial = None;
        self.message = None;
        self.pending = None;
        self.find = None;
        self.serial = self.serial.wrapping_add(1);
    }
}
impl Live {
    pub(super) fn position(&self) -> (usize, f32, f32) {
        let first = self.layout.visible().first().copied();
        (
            first.map_or(0, |r| r.index),
            first.map_or(0., |r| (-r.top / r.height).max(0.)),
            self.layout.zoom,
        )
    }
    pub(super) fn restore(&mut self, pos: (usize, f32, f32)) {
        self.layout.zoom = pos.2;
        self.restore_position = Some((pos.0, pos.1));
    }
    fn highlight(
        &self,
        win: &mut Window,
        i: usize,
        origin: Point<Pixels>,
        width: f32,
        page: &Page,
    ) {
        let Some((index, a, b)) = self.reading.selection else {
            return;
        };
        let Some(map) = &page.paper else { return };
        if index != i {
            return;
        }
        let scale = width / self.layout.size(i).w;
        for g in map.text.get(a..b).unwrap_or_default() {
            if g.0 < 32 || g.3 <= g.1 || g.4 <= g.2 {
                continue;
            }
            let rect = Bounds::new(
                origin + point(px(g.1 * scale), px(g.2 * scale)),
                size(px((g.3 - g.1) * scale), px((g.4 - g.2) * scale)),
            );
            win.paint_quad(gpui::fill(rect, gpui::rgba(0x1683ed55)));
        }
    }
    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some((i, a, b)) = self.reading.selection
            && let Some(map) = self.pages.get(&i).and_then(|p| p.paper.as_ref())
            && b <= map.text.len()
        {
            let text = map.string(a, b);
            log::debug!("Preview copied {} characters", text.chars().count());
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        } else if self.reading.loading.is_some() {
            self.reading.want_copy = true;
        }
    }
    fn interact(
        &mut self,
        pos: Point<Pixels>,
        released: bool,
        ctrl: bool,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((i, x, y)) = self.reading.anchor else {
            return;
        };
        if released {
            self.reading.anchor = None;
        }
        let (sx, sy) = self.pos(pos);
        let Some((j, u, v)) = self.layout.hit(sx, sy) else {
            return;
        };
        if i != j || self.reading.saving {
            return;
        }
        let click = (x - u).abs() + (y - v).abs() < 2.;
        if click && !released {
            return;
        }
        if click && self.session.is_some() && !ctrl {
            self.jump_source(i, x, y, cx);
            return;
        }
        win.focus(&self.reading.focus, cx);
        self.reading.target = Some((i, x, y, u, v, click, released));
        if self.pages.get(&i).is_some_and(|p| p.paper.is_some()) {
            self.read_target(cx);
            return;
        }
        let Some(session) = &self.session else { return };
        if self.reading.loading.is_some() {
            return;
        }
        let task = cx.background_spawn(live_text(session.server.clone(), self.source.clone(), i));
        let revision = self.revision;
        self.reading.loading = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |v, cx| {
                v.reading.loading = None;
                if v.revision != revision {
                    return;
                }
                match result {
                    Ok(map) => {
                        if let Some(page) = v.pages.get_mut(&i) {
                            page.paper = Some(map);
                            v.read_target(cx);
                        }
                    }
                    Err(e) => {
                        v.reading.message = Some(e.to_string().into());
                        cx.notify();
                    }
                }
            })
            .ok();
        }));
    }
    fn read_target(&mut self, cx: &mut Context<Self>) {
        let Some((i, x, y, u, v, click, end)) = self.reading.target else {
            return;
        };
        let Some(map) = self.pages.get(&i).and_then(|p| p.paper.as_ref()) else {
            return;
        };
        if click
            && let Some((_, _, _, _, link)) = map
                .links
                .iter()
                .find(|l| x >= l.0 && x <= l.2 && y >= l.1 && y <= l.3)
        {
            if let Some(p) = link
                .strip_prefix('#')
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|n| *n < self.layout.total)
            {
                self.layout.jump(p, 0., 0.);
                self.scrolled(cx);
            } else if let Ok(url) = url::Url::parse(link)
                && matches!(url.scheme(), "http" | "https")
                && url.host_str().is_some()
            {
                cx.open_url(url.as_str());
            }
            return;
        }
        let Some(start) = map.nearest(x, y) else {
            return;
        };
        let Some(last) = map.nearest(u, v) else {
            return;
        };
        let (l, r) = map.line(start);
        let (a, b) = if click {
            (l, r)
        } else {
            (start.min(last), start.max(last) + 1)
        };
        self.reading.selection = Some((i, a, b));
        if end && self.reading.edit.is_some() && self.reading.pending.is_none() {
            if a < l || b > r {
                self.reading.message = Some("Select text on a single line.".into());
                cx.notify();
                return;
            }
            let equation = click
                .then(|| map.equation(start, self.layout.size(i).w))
                .flatten();
            let mut old = map.string(a, b).trim().to_owned();
            let line = (!click).then(|| map.string(l, r).trim().to_owned());
            let mut fallback = None;
            if equation.is_some() {
                old.clear();
            } else if click {
                let text = old.trim_end_matches(['。', '.']);
                if text.ends_with([']', ')', '）', '】', '〕'])
                    && let Some(k) = text.rfind(['[', '(', '（', '【', '〔'])
                    && k >= 4
                    && text[k..]
                        .chars()
                        .skip(1)
                        .take_while(|c| c.is_ascii_digit())
                        .count()
                        + 2
                        == text[k..].chars().count()
                    && map.string(l, start).len() < k
                {
                    fallback = Some(text[..k].trim_end().to_owned());
                }
            }
            self.reading.pending = Some(Correction {
                page: i + 1,
                old,
                line,
                equation,
                fallback,
            });
            self.send_edit(None, cx);
        }
        if self.reading.want_copy {
            self.reading.want_copy = false;
            self.copy(cx);
        }
        cx.notify();
    }
    fn send_edit(&mut self, value: Option<String>, cx: &mut Context<Self>) {
        let Some(edit) = &self.reading.edit else {
            return;
        };
        let Some(p) = &self.reading.pending else {
            return;
        };
        self.reading.serial = self.reading.serial.wrapping_add(1);
        let message = json!([
            self.reading.serial,
            p.page,
            p.old,
            value,
            p.line,
            p.equation
        ])
        .to_string();
        if message.len() > 16384 || edit.try_send(message).is_err() {
            self.reading.message = Some("Select a shorter range or refresh the PDF.".into());
            self.reading.pending = None;
            self.reading.field = None;
        } else {
            self.reading.saving = value.is_some();
            self.reading.message = Some(
                if value.is_some() {
                    "Saving…"
                } else {
                    "Checking source…"
                }
                .into(),
            );
        }
        cx.notify();
    }
    pub(super) fn reply(
        &mut self,
        id: u32,
        ok: bool,
        note: String,
        literal: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.reading.serial != id {
            return;
        }
        let applying = self.reading.saving;
        self.reading.saving = false;
        if ok && applying {
            log::debug!("Preview correction saved");
            self.reading.dismiss();
            cx.notify();
            return;
        }
        if let Some(edit) = self.reading.pending.as_mut() {
            if ok {
                edit.old = literal.unwrap_or_default();
                self.reading.initial = Some(edit.old.clone());
            } else if !applying {
                if note.starts_with("原稿の本文と一致しません")
                    && let Some(prefix) = edit.fallback.take()
                {
                    edit.old = prefix;
                    self.send_edit(None, cx);
                    return;
                }
                self.reading.pending = None;
            }
        }
        self.reading.message = Some(note.into());
        log::debug!("Preview correction ready={ok}");
        cx.notify();
    }

    pub(super) fn find(&mut self, cx: &mut Context<Self>) {
        if self.session.is_some() || self.reading.saving {
            return;
        }
        self.reading.dismiss();
        self.reading.find = Some(Find::default());
        self.reading.initial = Some(String::new());
        cx.notify();
    }
    fn next_hit(&mut self, back: bool, cx: &mut Context<Self>) {
        let Some(find) = &mut self.reading.find else {
            return;
        };
        let count = find.hits.len();
        if count == 0 {
            self.reading.message = Some("No matches".into());
            cx.notify();
            return;
        }
        find.index = if back {
            (find.index + count - 1) % count
        } else {
            (find.index + 1) % count
        };
        let (p, a, b, x, y) = find.hits[find.index];
        self.reading.message = Some(format!("{} / {count}", find.index + 1).into());
        self.reading.selection = Some((p, a, b));
        self.layout.jump(p, x, y);
        self.scrolled(cx);
    }
    fn submit(&mut self, back: bool, cx: &mut Context<Self>) {
        if self.reading.saving {
            return;
        }
        let Some(field) = &self.reading.field else {
            return;
        };
        let value = field.read(cx).text(cx);
        if let Some(find) = &mut self.reading.find {
            if value.is_empty() || value.len() > 16384 {
                return;
            }
            if value == find.query {
                self.next_hit(back, cx);
                return;
            }
            find.query = value.clone();
            find.hits.clear();
            self.reading.message = Some("Searching…".into());
            let path = self.source.clone();
            self.reading.loading = Some(cx.spawn(async move |this, cx| {
                let result = pdf_worker(&path, 0, 0, Some(value.into_bytes()), true)
                    .await
                    .and_then(|b| Ok(serde_json::from_slice::<Vec<Hit>>(&b)?));
                this.update(cx, |v, cx| {
                    v.reading.loading = None;
                    let Some(find) = &mut v.reading.find else {
                        return;
                    };
                    match result {
                        Ok(hits) => {
                            log::debug!("PDF search hits={}", hits.len());
                            find.hits = hits;
                            find.index = if back {
                                0
                            } else {
                                find.hits.len().saturating_sub(1)
                            };
                            v.next_hit(back, cx);
                        }
                        Err(err) => {
                            find.query.clear();
                            v.reading.message = Some(err.to_string().into());
                            cx.notify();
                        }
                    }
                })
                .ok();
            }));
            cx.notify();
        } else {
            self.send_edit(Some(value), cx);
        }
    }
    fn key(&mut self, event: &gpui::KeyDownEvent, win: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        match key.key.as_str() {
            "c" if key.modifiers.control && self.reading.field.is_none() => self.copy(cx),
            "f" if key.modifiers.control && self.session.is_none() => self.find(cx),
            "escape" if !self.reading.saving => {
                self.reading.dismiss();
                win.focus(&self.reading.focus, cx);
                cx.notify();
            }
            "enter" if self.reading.field.is_some() => self.submit(key.modifiers.shift, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
    fn with_controls(
        &mut self,
        body: impl IntoElement,
        win: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if let Some(text) = self.reading.initial.take() {
            log::debug!("Preview field opened");
            let field = cx.new(|cx| {
                let mut e = Editor::single_line(win, cx);
                e.set_text(text, win, cx);
                e
            });
            win.focus(&field.focus_handle(cx), cx);
            self.reading.field = Some(field);
        }
        let mut wrap = v_flex().size_full().min_h_0();
        if self.reading.field.is_some() || self.reading.message.is_some() {
            let mut row = h_flex()
                .w_full()
                .px_2()
                .gap_1()
                .capture_key_down(cx.listener(Self::key));
            if let Some(label) = &self.reading.message {
                wrap = wrap.child(div().px_2().text_sm().child(label.clone()));
            }
            if let Some(field) = &self.reading.field {
                row = row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .border_1()
                        .border_color(cx.theme().colors().border)
                        .p_1()
                        .child(field.clone()),
                );
                if self.reading.find.is_some() {
                    row = row.child(
                        Button::new("prev-match", "‹")
                            .on_click(cx.listener(|v, _, _, cx| v.submit(true, cx))),
                    );
                }
                row = row.child(
                    Button::new(
                        "commit",
                        if self.reading.find.is_some() {
                            "Find next"
                        } else {
                            "Apply and save"
                        },
                    )
                    .disabled(self.reading.saving)
                    .on_click(cx.listener(|v, _, _, cx| v.submit(false, cx))),
                );
            }
            wrap = wrap.child(
                row.child(
                    Button::new("close-field", "Close")
                        .disabled(self.reading.saving)
                        .on_click(cx.listener(|v, _, win, cx| {
                            v.reading.dismiss();
                            win.focus(&v.reading.focus, cx);
                            cx.notify();
                        })),
                ),
            );
        }
        wrap.child(body)
    }
}
