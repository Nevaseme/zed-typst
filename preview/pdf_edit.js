// SPDX-License-Identifier: GPL-3.0-or-later
const el = s => document.querySelector(s);
const paper = el("main"), canvas = el("canvas"), runs = el("#runs");
const form = el("form"), field = el("input"), save = el("#save"), status = el("#status");
const back = el("#back"), forward = el("#forward");
const hint = "本文をクリック、または直したい部分をドラッグ";
let api, pdf, number = 1, serial = 0, original, saving = false, drawing = false, timer;
let pending = null, lineHint = null, equation = null;
function send(value) {
    const message = JSON.stringify([++serial, number, original, value, lineHint, equation]);
    if (new TextEncoder().encode(message).length > 16384) {
        window.pdfReply(serial, false, "選択範囲が長すぎます。短い範囲を選んでください。");
        return;
    }
    window.ipc.postMessage(message);
}
function close() {
    if (saving) return;
    ++serial;
    pending = null;
    form.hidden = true;
    status.textContent = hint;
    getSelection().removeAllRanges();
}
function edit(run, event, parts) {
    if (drawing || saving || pending || !form.hidden) return;
    const selection = getSelection();
    equation = run.dataset.equation ? Number(run.dataset.equation) : null;
    if (equation !== null) {
        pending = {run};
        original = "";
        lineHint = null;
        status.textContent = "式（" + equation + "）を確認中…";
        send(null);
        return;
    }
    const selected = !selection.isCollapsed && runs.contains(selection.anchorNode)
        && runs.contains(selection.focusNode);
    original = (selected ? selection.toString() : run.textContent).trim();
    if (!original || original.includes("\n") || (selected &&
        (!run.contains(selection.anchorNode) || !run.contains(selection.focusNode)))) {
        status.textContent = "1行の中で選択してください。";
        return;
    }
    lineHint = selected && original !== run.textContent.trim() ? run.textContent.trim() : null;
    // A generated citation can share the baseline with its sentence. Retry
    // only the literal prefix, never a drag selection or the citation itself.
    let prefix = null;
    const citation = original.match(/(?:\[\d+\]|〔\d+〕|【\d+】|（\d+）|\(\d+\))[。.]?$/u);
    if (!selected && citation && citation.index >= 4) {
        const range = document.createRange();
        range.setStart(run.firstChild, run.textContent.lastIndexOf(citation[0]));
        range.setEndAfter(run.firstChild);
        if (event.clientX < range.getBoundingClientRect().left) {
            prefix = original.slice(0, citation.index).trimEnd();
        }
    }
    // Equations and emphasis can split a sentence into several fonts. If
    // the whole line is not source text, try only the part under the click.
    if (!selected && !prefix && parts.length > 1) {
        const rect = run.getBoundingClientRect();
        const x = (event.clientX - rect.left) * parts.at(-1).end / rect.width;
        const part = parts.find(item => item.start <= x && x < item.end)?.text.trim();
        if (part && part !== original && Array.from(part).length >= 3) prefix = part;
    }
    pending = {run, prefix};
    status.textContent = "原稿を確認中…";
    send(null);
}
window.pdfReply = (id, ok, message, literal) => {
    if (id !== serial) return;
    if (!ok) {
        if (pending?.prefix && message.startsWith("原稿の本文と一致しません")) {
            original = pending.prefix;
            pending.prefix = null;
            send(null);
            return;
        }
        pending = null;
        status.textContent = message;
        if (!saving) return;
        saving = false;
        el("#cancel").disabled = false;
        field.disabled = false;
        save.disabled = false;
        return;
    }
    if (saving) { status.textContent = "保存しました。PDF を更新中…"; return; }
    if (!pending) return;
    const rect = pending.run.getBoundingClientRect(), bounds = paper.getBoundingClientRect();
    pending = null;
    original = literal ?? original;
    field.value = original;
    save.disabled = true;
    form.hidden = false;
    form.style.top = Math.max(0, rect.top - bounds.top - 9) + "px";
    form.style.left = Math.max(0, Math.min(bounds.width - form.offsetWidth, rect.left - bounds.left - 8)) + "px";
    status.textContent = equation === null ? "" : "Typst 記法で編集（$ は不要）";
    field.setAttribute("aria-label", equation === null ? "PDFの本文" : "Typstの数式");
    el("#target").textContent = message;
    field.disabled = false;
    form.scrollIntoView({block:"nearest"});
    field.focus();
    field.select();
};
field.oninput = () => { save.disabled = field.value === original || !field.value.trim(); };
form.onsubmit = e => {
    e.preventDefault();
    if (saving || save.disabled) return;
    saving = field.disabled = save.disabled = el("#cancel").disabled = true;
    status.textContent = "保存中…";
    send(field.value);
};
el("#cancel").onclick = close;
document.addEventListener("keydown", e => { if (e.key === "Escape" && !e.isComposing) close(); });
function fail(e) {
    status.textContent = "PDF を開けませんでした。Tools → Refresh で再試行してください。";
    console.error(e);
}
async function draw(pageNumber) {
    if (drawing || pending || !form.hidden || !pdf) return;
    drawing = true;
    back.disabled = forward.disabled = true;
    runs.replaceChildren();
    try {
        const page = await pdf.getPage(pageNumber);
        const natural = page.getViewport({scale:1});
        const scale = Math.min(2, Math.max(120, document.documentElement.clientWidth - 24) / natural.width);
        const viewport = page.getViewport({scale});
        const ratio = Math.min(devicePixelRatio || 1, 2, Math.sqrt(5000000 / (viewport.width * viewport.height)));
        canvas.width = Math.ceil(viewport.width * ratio);
        canvas.height = Math.ceil(viewport.height * ratio);
        paper.style.width = viewport.width + "px";
        const ctx = canvas.getContext("2d", {alpha:false});
        await page.render({canvasContext:ctx, viewport, transform:[ratio,0,0,ratio,0,0]}).promise;
        const content = await page.getTextContent();
        const lines = [], labels = [];
        for (const item of content.items) {
            if (!item.str || item.dir === "ttb") continue;
            const [a,b,c,d,x,y] = api.Util.transform(viewport.transform, item.transform);
            if (a <= 0 || Math.abs(b) > 0.01 || Math.abs(c) > 0.01) continue;
            const h = Math.abs(d), w = item.width * scale;
            if (!h || !w) continue;
            // Typst's grid puts the equation number at the right margin.
            // Match the whole band, including separately rendered subscripts.
            const label = item.str.trim().match(/^[（(]([0-9]{1,6})[）)]$/);
            if (label && x > viewport.width * .64) {
                labels.push({n:label[1],x,mid:y-h*.36,h});
            }
            const last = lines.at(-1);
            const gap = last ? x - (last.x + last.width) : Infinity;
            if (last && !last.end && Math.abs(y-last.y) < h*.15 && gap >= -h*.12 && gap < h*.65) {
                const space = gap > h*.17 && !/\s$/.test(last.text) && !/^\s/.test(item.str) ? " " : "";
                last.text += space + item.str;
                last.width = x + w - last.x;
                const part = last.parts.at(-1);
                if (item.fontName === part.font) {
                    part.text += space + item.str;
                    part.end = last.width;
                } else {
                    last.parts.push({start:x-last.x,end:last.width,text:item.str,font:item.fontName});
                }
                last.end = item.hasEOL;
            } else {
                lines.push({x, y, width:w, h, text:item.str, end:item.hasEOL,
                    parts:[{start:0,end:w,text:item.str,font:item.fontName}]});
            }
        }
        for (const label of labels) {
            const band = lines.filter(l => Math.abs(l.y-l.h*.36-label.mid) <= label.h*.64
                && l.x <= label.x + label.h*.2);
            // Require a separate expression before the number. The host will
            // additionally require a unique, literal #eq call in the sources.
            if (!band.some(l=>l.x < label.x - label.h*3)
                || !band.some(l=>/[=+→←⇌≃∝−×∑∫]/u.test(l.text) || l.h < label.h*.88)) continue;
            for (const line of band) {
                line.equation = line.equation === undefined ? label.n : null;
            }
        }
        const frag = document.createDocumentFragment();
        for (const line of lines) {
            if (!line.text.trim()) continue;
            const span = document.createElement("span");
            span.className = "run";
            span.textContent = line.text;
            if (line.equation) {
                span.dataset.equation = line.equation;
                span.title = "式（" + line.equation + "）を編集";
            }
            ctx.font = line.h + "px serif";
            const sx = line.width / Math.max(1, ctx.measureText(line.text).width);
            Object.assign(span.style, {left:line.x+"px", top:(line.y-line.h*.88)+"px",
                fontSize:line.h+"px", transform:"scaleX("+sx+")"});
            span.onmouseup = event => { if (event.button === 0) edit(span, event, line.parts); };
            frag.appendChild(span);
        }
        runs.appendChild(frag);
        if (number !== pageNumber) scrollTo(0, 0);
        number = pageNumber;
        el("#page").textContent = number + " / " + pdf.numPages;
        status.textContent = hint;
        page.cleanup();
    } catch (e) { fail(e); }
    finally {
        drawing = false;
        back.disabled = number <= 1;
        forward.disabled = number >= pdf.numPages;
    }
}
back.onclick = () => draw(number - 1);
forward.onclick = () => draw(number + 1);
window.onresize = () => { clearTimeout(timer); timer = setTimeout(() => draw(number), 160); };
try {
    api = await import("/pdf.min.mjs");
    api.GlobalWorkerOptions.workerSrc = "/pdf.worker.min.mjs";
    const response = await fetch("/paper.pdf");
    if (!response.ok) throw Error("PDF unavailable");
    pdf = await api.getDocument({data:new Uint8Array(await response.arrayBuffer()),
        isEvalSupported:false, useWasm:false, enableXfa:false}).promise;
    await draw(Math.min(Number(location.search.slice(1)) || 1, pdf.numPages));
} catch (e) { fail(e); }
