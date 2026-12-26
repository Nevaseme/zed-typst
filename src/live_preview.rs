// SPDX-License-Identifier: GPL-3.0-or-later
//! Keep Tinymist's preview session for source mapping and change notifications.
//! Page pixels come from the same server's in-memory exports.
use super::live_pages::{self as pages, Layout, MAX_CACHE, MAX_PAGES};
use super::*;
use gpui::{MouseButton, Point, RenderImage, point, size};
use std::collections::BTreeMap;
use std::sync::{Mutex, Weak};

include!("native_pdf.rs");

type Strips = Vec<pages::Strip<Arc<RenderImage>>>;
type Rendered = (
    usize,
    u64,
    Option<(pages::PageSize, Strips)>,
    Option<Arc<pages::Scene>>,
    Option<Paper>,
);

#[derive(Clone, Copy, PartialEq, Eq)]
struct Target {
    index: usize,
    width: u32,
    revision: u64,
}

struct RenderJob {
    target: Target,
    path: PathBuf,
    server: Option<Weak<LanguageServer>>,
    previous: Option<(u64, Option<Arc<pages::Scene>>, Strips)>,
}

impl RenderJob {
    fn start(self, executor: &gpui::BackgroundExecutor) -> Pending {
        let start = Instant::now();
        Pending {
            target: self.target,
            start,
            task: executor.spawn(self.run(start)),
        }
    }
    async fn run(self, start: Instant) -> Result<Rendered> {
        let Self {
            target: Target { index, width, .. },
            previous,
            server,
            path,
        } = self;
        let Some(server) = server else {
            return saved_page(path, index, width).await;
        };
        let server = server.upgrade().context("Tinymist stopped")?;
        let mut value = command(
            &server,
            "tinymist.exportSvg",
            vec![
                json!(path),
                json!({"pages":[(index+1).to_string()]}),
                json!({"write":false}),
            ],
        )
        .await?
        .context("No compiled document")?;
        let total = value["total_pages"]
            .as_u64()
            .context("Missing page count")? as usize;
        ensure!(total <= MAX_PAGES, "Too many pages");
        if index >= total {
            return anyhow::Ok((total, 0, None, None, None));
        }
        let item = &mut value["items"][0];
        ensure!(
            item["page"].as_u64() == Some(index as u64),
            "Unexpected page"
        );
        let Value::String(data) = item["data"].take() else {
            anyhow::bail!("Missing SVG")
        };
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        data.hash(&mut hasher);
        let hash = hasher.finish();
        if previous.as_ref().is_some_and(|p| p.0 == hash) {
            return Ok((total, hash, None, previous.and_then(|p| p.1), None));
        }
        let prior = previous.as_ref().and_then(|(_, scene, _)| scene.as_deref());
        let raster_start = Instant::now();
        let mut bitmap = pages::rasterize(&data, width, prior)?;
        let old = previous
            .as_ref()
            .map_or(&[][..], |(_, _, strips)| strips.as_slice());
        let mut fresh = 0usize;
        let image = bitmap.strips(
            old,
            |img| img.as_bytes(0),
            |w, h, data| {
                fresh += data.len();
                let buf = image::RgbaImage::from_raw(w, h, data).context("Invalid bitmap")?;
                Ok(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
            },
        )?;
        log::trace!(
            "Live raster page={} partial={} export={:.1}ms draw={:.1}ms patched={} strips={} new_bytes={}",
            index + 1,
            bitmap.reused,
            raster_start.duration_since(start).as_secs_f64() * 1000.,
            raster_start.elapsed().as_secs_f64() * 1000.,
            bitmap.patched,
            image.len(),
            fresh
        );
        // Different SVG can still produce identical pixels.
        let frame = (fresh != 0).then_some((bitmap.size, image));
        Ok((total, hash, frame, bitmap.scene.map(Arc::from), None))
    }
}

struct Pending {
    target: Target,
    start: Instant,
    task: Task<Result<Rendered>>,
}

struct Page {
    revision: u64,
    resolution: u32,
    hash: u64,
    scene: Option<Arc<pages::Scene>>,
    image: Strips,
    painted: Cell<bool>,
    paper: Option<Paper>,
}

impl Page {
    fn bytes(&self) -> usize {
        self.image
            .iter()
            .map(|s| s.image.as_bytes(0).map_or(0, <[u8]>::len))
            .sum()
    }
    fn release(&self, next: Option<&Page>, cx: &mut App) {
        for strip in &self.image {
            if next.is_none_or(|p| {
                !p.image
                    .iter()
                    .any(|new| Arc::ptr_eq(&strip.image, &new.image))
            }) {
                cx.drop_image(strip.image.clone(), None);
            }
        }
    }
}

pub(super) struct Live {
    origin: (WeakEntity<Preview>, gpui::AnyWindowHandle),
    window: Option<gpui::AnyWindowHandle>,
    viewport: Bounds<Pixels>,
    scale: f32,
    layout: Layout,
    pages: BTreeMap<usize, Page>,
    preferred: Option<usize>,
    revision: u64,
    rendering: Option<Task<()>>,
    prefetch: Option<Task<()>>,
    _socket: Option<Task<()>>,
    idle_page: Arc<Mutex<Option<RenderJob>>>,
    clicked: Option<Instant>,
    sender: smol::channel::Sender<String>,
    session: Option<Session>,
    source: PathBuf,
    visible: bool,
    ready: Arc<AtomicBool>,
    follow: bool,
    pending: Option<(usize, f32, f32)>,
    // Keep the page-space source anchor after the scroll has completed.
    cursor: Option<(usize, f32, f32)>,
    failure: Option<SharedString>,
    drag: Option<(f32, f32)>,
    reading: Reading,
    restore_position: Option<(usize, f32)>,
}

pub(super) async fn connect(
    port: u16,
) -> Result<async_tungstenite::WebSocketStream<smol::net::TcpStream>> {
    let tcp = smol::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).await?;
    tcp.set_nodelay(true)?;
    Ok(
        async_tungstenite::client_async(format!("ws://127.0.0.1:{port}/"), tcp)
            .await?
            .0,
    )
}

enum Update {
    Changed(Option<Pending>, Option<usize>),
    Unchanged,
    Jump((usize, f32, f32)),
}

// Read the socket off the window thread. Once Tinymist has compiled an edit,
// the first visible page can start exporting while GPUI is still handling
// input. Keep at most one prepared job. No polling or additional LSP session.
async fn watch(
    port: u16,
    requests: smol::channel::Receiver<String>,
    updates: smol::channel::Sender<Update>,
    idle: Arc<Mutex<Option<RenderJob>>>,
    executor: gpui::BackgroundExecutor,
) {
    use async_tungstenite::tungstenite::Message;
    use futures::{FutureExt as _, StreamExt as _};

    for attempt in 0..4 {
        if attempt > 0 {
            executor.timer(Duration::from_millis(250 * attempt)).await;
        }
        let result: Result<()> = async {
            let mut socket = connect(port).await?;
            let mut frames = pages::FrameHistory::default();
            socket.send(Message::Text("current".into())).await?;
            loop {
                let incoming = futures::select_biased! {
                    request = requests.recv().fuse() => {
                        let Ok(request) = request else { return Ok(()) };
                        socket.send(Message::Text(request.into())).await?;
                        continue;
                    }
                    incoming = socket.next().fuse() => incoming,
                };
                let data = incoming.context("Preview disconnected")??;
                ensure!(!data.is_close(), "Preview closed");
                let raw = data.into_data();
                let update = if raw.starts_with(b"diff-v1,") || raw.starts_with(b"new,") {
                    if frames.repeated(&raw) {
                        Update::Unchanged
                    } else {
                        let job = idle.try_lock().ok().and_then(|mut slot| slot.take());
                        let preferred = frames.preferred();
                        let eager =
                            job.filter(|job| preferred.is_none_or(|i| i == job.target.index));
                        Update::Changed(
                            eager.map(|mut job| {
                                job.target.revision += 1;
                                job.start(&executor)
                            }),
                            preferred,
                        )
                    }
                } else if let Some(pos) = pages::parse_jump(&raw) {
                    Update::Jump(pos)
                } else {
                    continue;
                };
                drop(raw);
                if updates.send(update).await.is_err() {
                    return Ok(());
                }
            }
        }
        .await;
        if result.is_ok() || requests.is_closed() {
            return;
        }
        log::debug!("Typst preview socket: {:?}", result.err());
    }
}

impl Live {
    pub(super) fn new(
        session: Option<Session>,
        source: PathBuf,
        port: u16,
        ready: Arc<AtomicBool>,
        follow: bool,
        origin: (WeakEntity<Preview>, gpui::AnyWindowHandle),
        edit: Option<smol::channel::Sender<String>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (sender, receiver) = smol::channel::bounded::<String>(8);
        let (updates, events) = smol::channel::bounded(4);
        let idle_page = Arc::new(Mutex::new(None));
        let task = session.as_ref().map(|_| {
            let worker = cx.background_spawn(watch(
                port,
                receiver,
                updates,
                idle_page.clone(),
                cx.background_executor().clone(),
            ));
            cx.spawn(async move |this, cx| {
                let _worker = worker;
                while let Ok(update) = events.recv().await {
                    if this
                        .update(cx, |view, cx| view.receive(update, cx))
                        .is_err()
                    {
                        return;
                    }
                }
                this.update(cx, |view, cx| {
                    view.error("Tinymist disconnected. Refresh the preview.", cx);
                })
                .ok();
            })
        });
        cx.on_release(|v, cx| {
            for (_, p) in std::mem::take(&mut v.pages) {
                p.release(None, cx);
            }
        })
        .detach();
        Self {
            origin,
            window: None,
            viewport: Bounds::default(),
            scale: 1.,
            layout: Layout::new(),
            pages: BTreeMap::new(),
            preferred: None,
            revision: u64::from(session.is_none()),
            rendering: None,
            prefetch: None,
            _socket: task,
            idle_page,
            clicked: None,
            sender,
            session,
            source,
            visible: true,
            ready,
            follow,
            pending: None,
            cursor: None,
            failure: None,
            drag: None,
            restore_position: None,
            reading: Reading::new(edit, cx),
        }
    }
    pub(super) fn visible(&self) -> bool {
        self.visible
    }
    pub(super) fn hide(&mut self) {
        self.prefetch = None;
        self.set_idle_page(None);
        self.visible = false;
        self.window = None;
        self.pending = None;
        self.cursor = None;
        self.drag = None;
    }
    pub(super) fn follow(&mut self, value: bool) {
        self.follow = value;
        self.pending = None;
        self.cursor = None;
    }
    pub(super) fn take_click(&mut self) -> bool {
        self.visible
            && self
                .clicked
                .take()
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
    }
    fn error(&mut self, message: &'static str, cx: &mut Context<Self>) {
        self.failure = Some(message.into());
        cx.notify();
    }
    fn apply_jump(&mut self, cx: &mut Context<Self>) {
        if let Some((index, x, y)) = self.pending
            && self.layout.width > 0.
            && index < self.layout.total
        {
            let old = (self.layout.x, self.layout.y);
            self.layout.jump(index, x, y);
            if self.pages.contains_key(&index) {
                self.pending = None;
            }
            log::debug!("Live jump page {}", index + 1);
            if old != (self.layout.x, self.layout.y) {
                self.refresh(cx);
                cx.notify();
            }
        }
    }
    fn request_paint(&self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(handle) = self.window else { return };
        // Request a normal paint on the window currently showing this page.
        // Windows can merge this with the editor's pending paint. GPUI still
        // owns the frame rate, layout, focus and presentation.
        let _ = handle.update(cx, |_, window, _| {
            use windows::Win32::{Foundation::HWND, Graphics::Gdi::InvalidateRect};
            if let Ok(handle) = HasWindowHandle::window_handle(window)
                && let RawWindowHandle::Win32(raw) = handle.as_raw()
            {
                // SAFETY: Only invalidate our own live HWND on the UI thread.
                // A normal GPUI frame will still run if the request fails.
                unsafe {
                    let _ = InvalidateRect(Some(HWND(raw.hwnd.get() as *mut _)), None, false);
                }
            }
        });
    }
    fn resolution(&self) -> u32 {
        // Quantise by 32 physical pixels to avoid rerasterizing on every
        // single pixel of a split-pane resize.
        ((self.layout.width() * self.scale).ceil() as u32)
            .clamp(32, 3072)
            .next_multiple_of(32)
    }
    fn next(&self, prepare: bool) -> Option<Target> {
        if !self.visible
            || self.revision == 0
            || self.layout.width <= 0.
            || self.layout.height <= 0.
        {
            return None;
        }
        let width = self.resolution();
        let mut slots = self.layout.visible();
        slots.sort_by_key(|p| {
            let area = (p.top + p.height).min(self.layout.height) - p.top.max(0.);
            // Age comes before area so a second visible page cannot starve
            // when the author keeps typing faster than we can rasterize.
            (
                self.pages.get(&p.index).map(|p| p.revision),
                self.preferred != Some(p.index),
                -(area as i32),
            )
        });
        slots
            .into_iter()
            .find(|p| {
                prepare
                    || self
                        .pages
                        .get(&p.index)
                        .is_none_or(|old| old.resolution != width || old.revision != self.revision)
            })
            .map(|p| Target {
                index: p.index,
                width,
                revision: self.revision,
            })
    }
    fn job(&mut self, prepare: bool) -> Option<RenderJob> {
        let target = self.next(prepare)?;
        let previous = self
            .pages
            .get_mut(&target.index)
            .filter(|p| p.resolution == target.width)
            .map(|p| {
                let scene = if prepare {
                    p.scene.clone()
                } else {
                    p.scene.take()
                };
                (p.hash, scene, p.image.clone())
            });
        Some(RenderJob {
            target,
            server: self.session.as_ref().map(|s| Arc::downgrade(&s.server)),
            path: self.source.clone(),
            previous,
        })
    }

    fn set_idle_page(&self, job: Option<RenderJob>) {
        if let Ok(mut page) = self.idle_page.lock() {
            *page = job;
        }
    }

    fn prepare_edit(&mut self) {
        if self.session.is_some() && self.failure.is_none() && !self.pages.is_empty() {
            // Only share the most visible page's existing Arc handles. No
            // image copies, new processes or background polling while idle.
            let job = self.job(true);
            self.set_idle_page(job);
        }
    }

    fn receive(&mut self, update: Update, cx: &mut Context<Self>) {
        let pending = match update {
            Update::Jump(pos) => {
                if self.follow
                    && self.visible
                    && self
                        .clicked
                        .is_none_or(|t| t.elapsed() > Duration::from_millis(200))
                {
                    if self.cursor != Some(pos) {
                        self.cursor = Some(pos);
                        cx.notify();
                    }
                    self.pending = Some(pos);
                    self.apply_jump(cx);
                }
                return;
            }
            Update::Unchanged if self.failure.is_none() && !self.pages.is_empty() => {
                log::trace!("Live unchanged cursor frame");
                return;
            }
            Update::Unchanged => None,
            Update::Changed(pending, preferred) => {
                self.preferred = preferred;
                pending
            }
        };
        self.reading.invalidate();
        self.prefetch = None;
        if self.reading.find.is_some() {
            cx.notify();
        }
        for p in self.pages.values_mut() {
            p.paper = None;
        }
        self.revision += 1;
        if self.failure.take().is_some() {
            cx.notify();
        }
        self.start_render(pending, cx);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.start_render(None, cx);
    }

    fn start_render(&mut self, pending: Option<Pending>, cx: &mut Context<Self>) {
        if self.rendering.is_some() {
            return;
        }
        let Some(target) = self.next(false) else {
            self.prepare_edit();
            return;
        };
        // A scroll, resize or newer update may have overtaken the worker.
        // Fall back to the normal visible-page queue in that case.
        let mut pending = pending.filter(|p| p.target == target);
        self.set_idle_page(None);
        self.rendering = Some(cx.spawn(async move |this, cx| {
            let mut failures = 0;
            loop {
                let queued = pending.is_some();
                let work = if let Some(work) = pending.take() {
                    work
                } else {
                    let Ok(Some(job)) = this.update(cx, |v, _| v.job(false)) else {
                        break;
                    };
                    job.start(cx.background_executor())
                };
                let Target {
                    index,
                    width,
                    revision,
                } = work.target;
                let start = work.start;
                log::trace!("Live export rev={revision} queued={queued}");
                let (total, hash, image, scene, paper) = match work.task.await {
                    Ok(data) => {
                        failures = 0;
                        data
                    }
                    Err(e) => {
                        failures += 1;
                        log::debug!("Live page export: {e}");
                        if failures >= 3 {
                            this.update(cx, |v, cx| {
                                v.error(
                                    if v.session.is_some() {
                                        "Waiting for a valid document."
                                    } else {
                                        "Cannot load this PDF page. Refresh the preview."
                                    },
                                    cx,
                                )
                            })
                            .ok();
                            break;
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(150 * failures))
                            .await;
                        continue;
                    }
                };
                if this
                    .update(cx, |v, cx| {
                        if !v.visible || width != v.resolution() {
                            return;
                        }
                        let count_changed = v.layout.total != total;
                        v.layout.set_count(total);
                        if v.failure.take().is_some() {
                            cx.notify();
                        }
                        if let Some((size, image)) = image {
                            let anchor = v.layout.visible().first().copied();
                            v.layout.set_size(index, size);
                            if let Some(anchor) = anchor {
                                v.layout.y = v.layout.top(anchor.index) - anchor.top;
                            }
                            if let Some(old) = v.pages.insert(
                                index,
                                Page {
                                    revision,
                                    resolution: width,
                                    hash,
                                    scene,
                                    image,
                                    painted: Cell::new(false),
                                    paper,
                                },
                            ) {
                                old.release(v.pages.get(&index), cx);
                            }
                            log::trace!(
                                "Live rendered page {}/{} width={} rev={} in {:.1}ms",
                                index + 1,
                                total,
                                width,
                                revision,
                                start.elapsed().as_secs_f64() * 1000.
                            );
                            v.request_paint(cx);
                        } else if let Some(page) = v.pages.get_mut(&index) {
                            page.revision = revision;
                            page.hash = hash;
                            page.scene = scene;
                        }
                        if count_changed {
                            cx.notify();
                        }
                        if let Some((p, ratio)) = v.restore_position.take() {
                            let p = p.min(total.saturating_sub(1));
                            v.layout.y = v.layout.top(p)
                                + ratio * v.layout.width() * v.layout.size(p).h
                                    / v.layout.size(p).w;
                        }
                        v.layout.clamp();
                        v.evict(cx);
                        v.apply_jump(cx);
                        if total == 0 {
                            // A later edit must be able to request page one again.
                            v.layout.total = 1;
                            v.error("The document has no pages.", cx);
                        }
                    })
                    .is_err()
                {
                    return;
                }
                if total == 0 {
                    break;
                }
            }
            this.update(cx, |v, _| {
                v.rendering = None;
                v.prepare_edit();
            })
            .ok();
        }));
    }
    fn evict(&mut self, cx: &mut Context<Self>) {
        let visible = self.layout.visible();
        let first = visible.first().map_or(0, |p| p.index);
        let end = visible.last().map_or(first, |p| p.index);
        let mut retained = 0;
        self.pages.retain(|&index, p| {
            let keep =
                index < self.layout.total && index >= first.saturating_sub(1) && index <= end + 1;
            if keep {
                // Keep parsed data for at most two visible pages. Adjacent
                // pages retain only their display bitmap.
                if index < first || index > end.min(first + 1) {
                    p.scene = None;
                }
                retained += p.bytes();
            } else {
                p.release(None, cx);
            }
            keep
        });
        if retained > MAX_CACHE {
            self.pages.retain(|&index, p| {
                if index < first || index > end {
                    p.release(None, cx);
                    false
                } else {
                    true
                }
            });
        }
    }

    pub(super) fn zoom(&mut self, factor: f32, anchor: Option<(f32, f32)>, cx: &mut Context<Self>) {
        self.prefetch = None;
        let l = &mut self.layout;
        l.resize(
            l.width,
            l.height,
            l.zoom * factor,
            anchor.unwrap_or((l.width * 0.5, l.height * 0.5)),
        );
        self.pending = None;
        self.refresh(cx);
        cx.notify();
    }
    fn pos(&self, p: Point<Pixels>) -> (f32, f32) {
        (
            (p.x - self.viewport.origin.x).into(),
            (p.y - self.viewport.origin.y).into(),
        )
    }
    fn wheel(&mut self, e: &gpui::ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = e.delta.pixel_delta(px(38.));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        if e.modifiers.control {
            self.zoom((dy / 400.).exp(), Some(self.pos(e.position)), cx);
        } else {
            let previous = self.layout.y;
            if e.modifiers.shift && dx == 0. {
                self.layout.x -= dy;
            } else {
                self.layout.x -= dx;
                self.layout.y -= dy;
            }
            self.scrolled(cx);
            if self.session.is_some() && self.layout.y != previous && self.layout.total > 2 {
                self.prefetch_neighbor(self.layout.y > previous, cx);
            }
        }
        cx.stop_propagation();
    }
    // A settled scroll may warm one following page. Never run an idle loop
    // or hold an extra parsed SVG. Visible pages and new edits take priority.
    fn prefetch_neighbor(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.prefetch = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(95))
                .await;
            let Ok(Some(job)) = this.update(cx, |v, _| {
                if !v.visible || v.rendering.is_some() || v.failure.is_some() {
                    return None;
                }
                let width = v.resolution();
                let retained = v.pages.values().map(Page::bytes).sum();
                let index = v.layout.neighbor(forward, width, retained)?;
                if v.pages
                    .get(&index)
                    .is_some_and(|p| p.revision == v.revision && p.resolution == width)
                {
                    return None;
                }
                Some(RenderJob {
                    target: Target {
                        index,
                        width,
                        revision: v.revision,
                    },
                    path: v.source.clone(),
                    server: Some(Arc::downgrade(&v.session.as_ref()?.server)),
                    previous: None,
                })
            }) else {
                return;
            };
            let Target {
                index,
                width,
                revision,
            } = job.target;
            let Ok((count, hash, Some((size, image)), _, _)) =
                job.start(cx.background_executor()).task.await
            else {
                return;
            };
            this.update(cx, |v, cx| {
                if !v.visible
                    || v.revision != revision
                    || v.resolution() != width
                    || v.layout.total != count
                    || v.rendering.is_some()
                    || v.layout.neighbor(forward, width, 0) != Some(index)
                {
                    return;
                }
                let page = Page {
                    revision,
                    resolution: width,
                    hash,
                    scene: None,
                    image,
                    painted: Cell::new(false),
                    paper: None,
                };
                let retained: usize = v.pages.values().map(Page::bytes).sum();
                if page.bytes() > 8 * 1024 * 1024 || retained + page.bytes() > MAX_CACHE {
                    return;
                }
                let visible = v.layout.visible();
                let anchor = visible.first().copied();
                // Reuse the off-screen cache slot behind the reader, instead
                // of retaining an extra full bitmap in both directions.
                if let (Some(first), Some(last)) = (anchor, visible.last()) {
                    v.pages.retain(|&i, old| {
                        let keep = i >= first.index && i <= last.index;
                        if !keep {
                            old.release(None, cx);
                        }
                        keep
                    });
                }
                v.layout.set_size(index, size);
                if let Some(p) = anchor {
                    v.layout.y = v.layout.top(p.index) - p.top;
                    v.layout.clamp();
                }
                if let Some(old) = v.pages.insert(index, page) {
                    old.release(None, cx);
                }
                log::trace!("Live prefetched page={} rev={revision}", index + 1);
            })
            .ok();
        }));
    }
    fn scrolled(&mut self, cx: &mut Context<Self>) {
        self.prefetch = None;
        self.pending = None;
        self.layout.clamp();
        self.evict(cx);
        self.refresh(cx);
        cx.notify();
    }
    fn thumb(&self) -> (f32, f32) {
        let h = self.layout.height;
        let max = self.layout.max_y();
        let len = (h * h / (h + max)).max(22.).min(h);
        ((h - len) * self.layout.y / max.max(1.), len)
    }
    fn press(&mut self, e: &gpui::MouseDownEvent, win: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = self.pos(e.position);
        if x >= self.layout.width - 10. && self.layout.max_y() > 0. {
            let (top, len) = self.thumb();
            if y < top || y > top + len {
                self.layout.y += if y < top { -0.9 } else { 0.9 } * self.layout.height;
                self.scrolled(cx);
            }
            self.drag = Some((y, self.layout.y));
            return;
        }
        if self.reading.pending.is_none()
            && let Some((index, x, y)) = self.layout.hit(x, y)
            && self
                .pages
                .get(&index)
                .is_some_and(|p| p.revision == self.revision)
        {
            self.reading.anchor = Some((index, x, y));
            self.reading.selection = None;
            self.reading.want_copy = false;
            if self.session.is_none() || e.modifiers.control {
                win.focus(&self.reading.focus, cx);
            }
            cx.stop_propagation();
            cx.notify();
        }
    }
    fn jump_source(&mut self, index: usize, x: f32, y: f32, cx: &mut Context<Self>) {
        {
            let pos = json!({"page_no":index+1,"x":x,"y":y});
            // Zed opens window/showDocument in the active pane. Finish the mouse
            // dispatch and restore the source pane before asking for the jump.
            let (preview, owner) = self.origin.clone();
            let view = cx.weak_entity();
            cx.defer(move |cx| {
                owner
                    .update(cx, |_, win, cx| {
                        let Some(preview) = preview.upgrade() else {
                            return;
                        };
                        let p = preview.read(cx);
                        if p.live
                            .as_ref()
                            .is_none_or(|v| v.entity_id() != view.entity_id())
                        {
                            return;
                        }
                        let workspace = p.workspace.upgrade();
                        let editor = p.editor.upgrade().or_else(|| p.root_editor(cx));
                        if let (Some(ws), Some(editor)) = (workspace, editor) {
                            ws.update(cx, |ws, cx| ws.activate_item(&editor, true, true, win, cx));
                        }
                        view.update(cx, |v, cx| {
                            if v.visible && v.sender.try_send(format!("src-point {pos}")).is_ok() {
                                v.clicked = Some(Instant::now());
                                if v.follow {
                                    v.cursor = Some((index, x, y));
                                    cx.notify();
                                }
                                log::debug!("Live click {pos}");
                            }
                        })
                        .ok();
                    })
                    .ok();
            });
        }
    }
    fn measure(&mut self, rect: Bounds<Pixels>, scale: f32, cx: &mut Context<Self>) {
        if self.viewport == rect && self.scale == scale {
            return;
        }
        self.viewport = rect;
        self.scale = scale;
        let l = &mut self.layout;
        l.resize(
            rect.size.width.into(),
            rect.size.height.into(),
            l.zoom,
            (0., 0.),
        );
        self.apply_jump(cx);
        self.refresh(cx);
        cx.notify();
    }
    fn paint(&self, b: Bounds<Pixels>, win: &mut Window) {
        let l = &self.layout;
        for rect in l.visible() {
            let origin = b.origin + point(px(l.left()), px(rect.top));
            let area = Bounds::new(origin, size(px(l.width()), px(rect.height)));
            if let Some(p) = self.pages.get(&rect.index) {
                let Some(last) = p.image.last() else { continue };
                let to_y =
                    |row: usize| origin.y + px(rect.height * (row as f32 / last.rows.end as f32));
                let mut ok = true;
                for strip in &p.image {
                    let y = to_y(strip.rows.start);
                    let bounds = Bounds::new(
                        point(origin.x, y),
                        size(area.size.width, to_y(strip.rows.end) - y),
                    );
                    if win
                        .paint_image(b, bounds, Default::default(), strip.image.clone(), 0, false)
                        .log_err()
                        .is_none()
                    {
                        ok = false;
                    }
                }
                self.highlight(win, rect.index, origin, f32::from(area.size.width), p);
                // Tinymist returns the baseline of a text span, not a glyph
                // offset. Mark the line without covering any glyphs or
                // invalidating the page bitmap on caret moves.
                if let Some((x, y)) = l.cursor_on(rect.index, self.cursor) {
                    let h = (13. * l.width() / l.size(rect.index).w).clamp(9., 36.);
                    let top = (y - h * 0.8).clamp(0., (rect.height - h).max(0.));
                    let band = Bounds::new(
                        origin + point(px(0.), px(top)),
                        size(area.size.width, px(h.min(rect.height))),
                    );
                    win.paint_quad(gpui::fill(band, gpui::rgba(0x1976d218)));
                    let marker = Bounds::new(
                        origin + point(px((x - 3.).max(0.)), px(top)),
                        size(px(2.5), band.size.height),
                    );
                    win.paint_quad(gpui::fill(marker, gpui::rgba(0x086bd6e0)));
                }
                if ok {
                    self.ready.store(true, Ordering::Release);
                    if !p.painted.replace(true) {
                        log::trace!(
                            "Live paint rev={} page={} x={} y={} width={} h={} scale={} ms={}",
                            p.revision,
                            rect.index + 1,
                            f32::from(origin.x),
                            f32::from(origin.y),
                            l.width(),
                            rect.height,
                            self.scale,
                            std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_millis()
                        );
                    }
                }
            } else {
                win.paint_quad(gpui::fill(area, gpui::rgb(0xffffff)));
            }
        }
        if l.max_y() > 0. {
            let (top, h) = self.thumb();
            win.paint_quad(gpui::fill(
                Bounds::new(
                    b.origin + point(px(l.width - 8.), px(top)),
                    size(px(6.), px(h)),
                ),
                gpui::rgba(0x888888aa),
            ));
        }
    }
}

impl Render for Live {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.window = Some(Window::window_handle(window));
        if !self.visible {
            self.visible = true;
            self.refresh(cx);
        }
        let weak = cx.weak_entity();
        let mut container = div()
            .relative()
            .flex_1()
            .w_full()
            .min_h_0()
            .overflow_hidden()
            .track_focus(&self.reading.focus)
            .on_key_down(cx.listener(Self::key))
            .on_scroll(cx.listener(Self::wheel))
            .on_pinch(cx.listener(|v, e: &gpui::PinchEvent, _, cx| {
                v.zoom(1. + e.delta, Some(v.pos(e.position)), cx)
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_move(cx.listener(|v, e: &gpui::MouseMoveEvent, win, cx| {
                if e.pressed_button == Some(MouseButton::Left) && v.reading.anchor.is_some() {
                    v.interact(e.position, false, false, win, cx);
                }
                if let Some((start, y)) = v.drag {
                    if e.pressed_button != Some(MouseButton::Left) {
                        v.drag = None;
                        return;
                    }
                    let (_, h) = v.thumb();
                    v.layout.y = y
                        + (v.pos(e.position).1 - start) * v.layout.max_y()
                            / (v.layout.height - h).max(1.);
                    v.scrolled(cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, e: &gpui::MouseUpEvent, win, cx| {
                    v.drag = None;
                    v.interact(e.position, true, e.modifiers.control, win, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|v, _, _, _| {
                    v.drag = None;
                    v.reading.anchor = None;
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, win, cx| {
                        let Some(view) = weak.upgrade() else { return };
                        let v = view.read(cx);
                        let scale = win.scale_factor();
                        if v.viewport != bounds || v.scale != scale {
                            let weak = weak.clone();
                            cx.defer(move |cx| {
                                weak.update(cx, |v, cx| v.measure(bounds, scale, cx)).ok();
                            });
                        }
                        view.read(cx).paint(bounds, win);
                    },
                )
                .size_full(),
            );
        let loading: SharedString = "Waiting for Tinymist…".into();
        if let Some(message) = self
            .failure
            .as_ref()
            .or_else(|| (self.pages.is_empty() && self.revision == 0).then_some(&loading))
        {
            container = container.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .bg(cx.theme().colors().panel_background)
                    .p_2()
                    .child(message.clone()),
            );
        }
        self.with_controls(container, window, cx)
    }
}
