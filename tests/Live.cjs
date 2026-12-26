// SPDX-License-Identifier: GPL-3.0-or-later
// node tests/Live.cjs <tinymist.exe> (Node 22+). Never write into a user project.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { pathToFileURL } = require("node:url");
const { spawn, execFileSync } = require("node:child_process");
const { setTimeout: delay } = require("node:timers/promises");

const root = fs.mkdtempSync(path.join(os.tmpdir(), "zed-typst-live-"));
const main = path.join(root, "main.typ");
const chapter = path.join(root, "章.typ");
const saved = path.join(root, "手元のコピー.pdf");
const uri = pathToFileURL(chapter).href;
const source = color => 'Alpha preview\n\n#rect(width: 50pt, height: 25pt, fill: rgb("' + color + '"))';
const original = source("ef2626");
fs.writeFileSync(main, 'First page #link("https://example.com/")[Reference]\n#pagebreak()\n#include "章.typ"');
fs.writeFileSync(chapter, original);

const server = spawn(path.resolve(process.argv[2]), ["lsp"], { cwd: root, windowsHide: true });
const closed = new Promise(resolve => server.once("close", resolve));
server.stderr.resume();
const pending = new Map();
const positions = [];
let bytes = Buffer.alloc(0), serial = 0, socket;
function send(msg) {
    const body = Buffer.from(JSON.stringify({jsonrpc: "2.0", ...msg}));
    server.stdin.write("Content-Length: " + body.length + "\r\n\r\n");
    server.stdin.write(body);
}
function request(method, params) {
    const id = ++serial;
    return new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(Error("Timeout " + method)), 20000);
        pending.set(id, msg => {
            clearTimeout(timer);
            pending.delete(id);
            if (msg.error) reject(Error(msg.error.message));
            else resolve(msg.result);
        });
        send({id, method, params});
    });
}
server.stdout.on("data", chunk => {
    bytes = Buffer.concat([bytes,chunk]);
    for (;;) {
        const start = bytes.indexOf("\r\n\r\n");
        if (start < 0) return;
        const end = start + 4 + Number(/Content-Length:\s*(\d+)/i.exec(bytes.subarray(0,start).toString())[1]);
        if (bytes.length < end) return;
        const msg = JSON.parse(bytes.subarray(start+4,end));
        bytes = bytes.subarray(end);
        if (msg.method === "window/showDocument") {
            positions.push(msg.params);
            send({id:msg.id, result:{success:true}});
        } else if (msg.method && msg.id != null) send({id:msg.id, result:null});
        else if (!msg.method) pending.get(msg.id)?.(msg);
    }
});

const command = (command, ...args) => request("workspace/executeCommand", {command, arguments:args});
async function checkPdf() {
    const result = await command("tinymist.exportPdf", main, {}, {write:false});
    const pdf = Buffer.from(result.data, "base64");
    assert.equal(pdf.subarray(0,5).toString(), "%PDF-");
    assert.ok(!fs.existsSync(path.join(root, "main.pdf")));
    if (!process.argv[3]) return;
    const run = (args, input) => execFileSync(process.argv[3], args, {input, windowsHide:true, timeout:15000, stdio:"pipe"});
    function pack(bytes) {
        const size = Buffer.alloc(4);
        size.writeUInt32LE(bytes.length);
        return Buffer.concat([size, bytes]);
    }
    function frame(file, page, width, data) {
        const out = run(["pdf-frame",file,String(page),String(width)], data);
        const end = 4 + out.readUInt32LE();
        const [count,w,h,glyphs,links] = JSON.parse(out.subarray(4,end).toString());
        assert.equal(count, 2);
        assert.equal(out.length-end, width*Math.ceil(width*h/w)*4);
        assert.ok(glyphs.length);
        return {text:glyphs.map(g=>String.fromCodePoint(g[0])).join(""), links};
    }
    const first = frame("-",0,0,pack(pdf));
    assert.ok(first.links.some(l=>l[4] === "https://example.com/"));
    fs.writeFileSync(saved, pdf);
    const second = frame(saved,1,256);
    assert.match(second.text,/Alpha/);
    const hits = JSON.parse(run(["pdf-search",saved,"0","0"],pack(Buffer.from("alpha"))));
    assert.equal(hits.length,1);
    assert.equal(hits[0][0],1);
    assert.equal(second.text.slice(hits[0][1],hits[0][2]), "Alpha");
    const lookup = query => JSON.parse(run(["pdf-search","-","0","0"],
        Buffer.concat([pack(pdf),pack(Buffer.from(query))])));
    const live = lookup("alpha");
    assert.equal(live.length,1);
    assert.deepEqual(live[0].slice(0,5),hits[0].slice(0,5));
    assert.ok(live[0][5][2]>live[0][5][0] && live[0][5][3]>live[0][5][1]);
    assert.deepEqual(lookup("not on any page"),[]);
    const unsaved = lookup("UnsavedBeta");
    assert.equal(unsaved.length,1);
    assert.equal(unsaved[0][0],1);
    // A broken pipe must not silently turn "alphabet" into a hit for "alpha".
    const truncated = pack(Buffer.from("alphabet")).subarray(0, 4 + 5);
    assert.throws(() => run(["pdf-search",saved,"0","0"],truncated),
        err => Number.isInteger(err.status) && err.status !== 0);
    assert.deepEqual(fs.readFileSync(saved),pdf);
    console.log("PASS in-memory PDF, links, rendered page, text and search offsets");
}
async function until(check, name) {
    for (let i=0; i<400; i++) {
        if (check()) return;
        await delay(25);
    }
    throw Error("Missing " + name);
}

async function run() {
    const folder = {uri:pathToFileURL(root).href, name:"test"};
    await request("initialize", {processId:process.pid, rootUri:folder.uri,
        capabilities:{window:{showDocument:{support:true}}}, workspaceFolders:[folder]});
    send({method:"initialized", params:{}});
    for (const file of [main, chapter]) {
        send({method:"textDocument/didOpen", params:{textDocument:{uri:pathToFileURL(file).href,
            version:1, languageId:"typst", text:fs.readFileSync(file,"utf8")}}});
    }
    const id = "native-regression";
    const start = await command("tinymist.doStartPreview", ["--task-id", id, "--data-plane-host",
        "127.0.0.1:0", "--partial-rendering", "true", main]);
    let frame = 0, jump;
    socket = new WebSocket("ws://127.0.0.1:" + start.dataPlanePort + "/");
    socket.binaryType = "arraybuffer";
    socket.onopen = () => socket.send("current");
    socket.onmessage = event => {
        const prefix = Buffer.from(event.data).subarray(0,100).toString();
        if (/^(diff-v1|new),/.test(prefix)) frame++;
        if (prefix.startsWith("jump,")) jump = prefix.slice(5).split(" ").map(Number);
    };
    await until(() => frame > 0, "first frame");
    async function checkPage(...colors) {
        const result = await command("tinymist.exportSvg", main, {pages:["2"]}, {write:false});
        assert.equal(result.total_pages,2);
        assert.equal(result.items.length,1);
        assert.equal(result.items[0].page,1);
        const svg = Buffer.from(result.items[0].data, "base64").toString().toLowerCase();
        for (const color of colors) assert.ok(svg.includes(color), "Missing color " + color);
        assert.ok(!fs.existsSync(path.join(root,"main.svg")));
    }
    await checkPage("ef2626");
    const previous = frame;
    send({method:"textDocument/didChange",params:{textDocument:{uri,version:2},
        contentChanges:[{text:source("243af2")}]}});
    await until(() => frame > previous, "unsaved update");
    await checkPage("243af2");
    const priorSearch = frame;
    send({method:"textDocument/didChange",params:{textDocument:{uri,version:3},
        contentChanges:[{text:source("243af2")+"\n\nUnsavedBeta"}]}});
    await until(() => frame>priorSearch,"unsaved search input");
    await checkPdf();
    assert.equal(fs.readFileSync(chapter,"utf8"),original);

    // Wait for a new frame for each edit, then export the visible page once.
    // Both main and included files must still reflect their unsaved changes.
    const originalMain = fs.readFileSync(main, "utf8");
    for (const [version, color] of [[2, "af4201"], [3, "02a4d9"]]) {
        const prior = frame;
        send({method:"textDocument/didChange", params:{
            textDocument:{uri:pathToFileURL(main).href, version},
            contentChanges:[{text:originalMain + "\n\n" + source(color)}]
        }});
        await until(() => frame > prior, "main document update");
        await checkPage(color, "243af2");
    }
    assert.equal(fs.readFileSync(main, "utf8"), originalMain);
    await command("tinymist.scrollPreview",id,{event:"panelScrollTo",filepath:chapter,line:0,character:2});
    await until(() => jump, "source location");
    assert.equal(jump[0],2);
    socket.send("src-point " + JSON.stringify({page_no:jump[0],x:jump[1]+3,y:jump[2]-4}));
    await until(() => positions.length, "reverse jump");
    const last = positions.at(-1);
    assert.equal(decodeURIComponent(last.uri).toLowerCase(),decodeURIComponent(uri).toLowerCase());
    assert.equal(last.selection.start.line,0);
    assert.ok(last.takeFocus);
    // "Alpha preview" also occurs in the main file, on the same page.
    // A second point must resolve to the other file and row.
    jump = null;
    positions.length = 0;
    await command("tinymist.scrollPreview",id,{event:"panelScrollTo",filepath:main,line:4,character:2});
    await until(() => jump, "second source location");
    socket.send("src-point " + JSON.stringify({page_no:jump[0],x:jump[1]+3,y:jump[2]-4}));
    await until(() => positions.length, "reverse jump to duplicate text");
    const other = positions.at(-1);
    assert.equal(decodeURIComponent(other.uri).toLowerCase(),decodeURIComponent(pathToFileURL(main).href).toLowerCase());
    assert.equal(other.selection.start.line,4);
    // Simulate an author typing in an included chapter at the end of a
    // paper. A stale SVG or stale jump into the old layout is a regression.
    const longMain = '#set page(paper:"a4")\n#for i in range(39) { [Page #i]; pagebreak() }\n#include "章.typ"';
    const beforeLayout = frame;
    send({method:"textDocument/didChange", params:{
        textDocument:{uri:pathToFileURL(main).href, version:4},
        contentChanges:[{text:longMain}]
    }});
    await until(() => frame > beforeLayout, "long manuscript");
    async function lastPage(color) {
        const result = await command("tinymist.exportSvg",main,{pages:["40"]},{write:false});
        assert.equal(result.total_pages,40);
        assert.equal(result.items.length,1);
        assert.equal(result.items[0].page,39);
        assert.ok(Buffer.from(result.items[0].data,"base64").toString().toLowerCase().includes(color));
    }
    await lastPage("243af2");
    for (const [version, color] of [[4,"c34567"], [5,"2155b0"]]) {
        const beforeEdit = frame;
        send({method:"textDocument/didChange",params:{textDocument:{uri,version},
            contentChanges:[{text:source(color)+"\n\nColumn 触媒 CO₂ $x^2$"}]}});
        await until(() => frame > beforeEdit, "unsaved edit on page 40");
        await lastPage(color);
    }
    jump = null;
    await command("tinymist.scrollPreview",id,{event:"panelScrollTo",filepath:chapter,line:4,character:2});
    await until(() => jump, "cursor on page 40");
    assert.equal(jump[0],40);
    assert.ok(jump.slice(1,3).every(v => Number.isFinite(v) && v>0));
    assert.equal(fs.readFileSync(chapter,"utf8"),original);
    assert.equal(fs.readFileSync(main,"utf8"),originalMain);
    console.log("PASS 40-page reflow, Japanese chapter, math and unsaved edits");
    await command("tinymist.doKillPreview",id);
    console.log("PASS native Live protocol, in-memory SVG, unsaved include and both jump directions");
}

run().catch(e => {console.error(e); process.exitCode=1;}).finally(async () => {
    socket?.close();
    if (server.exitCode === null) server.kill();
    await closed;
    for (const file of [main,chapter,saved]) if (fs.existsSync(file)) fs.unlinkSync(file);
    fs.rmdirSync(root);
});
