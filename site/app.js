// Static explorer for the Lean law corpus. No framework; data from ./data,
// evaluation through the wasm interpreter in ./pkg.
import init, { Corpus } from "./pkg/horei.js";

const LOCALE = (navigator.language || "ja").toLowerCase().startsWith("en") ? "en" : "ja";
const T = {
  ja: {
    footer: "Lean 4 で符号化した日本法。各定義は e-Gov 法令 XML の条・項・号に対応する。",
    laws: "法令", rules: "評価できる規定", decls: "定義", vectors: "検証ケース",
    coverage: "符号化率", cited: "直接引用", covered: "上位で引用", partial: "一部引用", none: "未符号化",
    unencoded: "未符号化", lean: "Lean", hide: "閉じる", notYet: "この条項はまだ符号化されていません。",
    provision: "条項", term: "用語", status: "区分", module: "モジュール", kind: "種別",
    deps: "参照している定義", usedBy: "参照されている定義", source: "Lean ソース", form: "判定フォーム",
    openForm: "この規定を判定する", graph: "依存グラフ", noIr: "評価不可",
    result: "結果", true_: "該当する（真）", false_: "該当しない（偽）", pending: "未確定 — 入力が必要です",
    needed: "入力待ち", consulted: "参照した規定", unknown: "未入力", yes: "はい", no: "いいえ",
    none: "なし", some: "あり", add: "追加", remove: "削除", known: "入力する", count: "件",
    open: "不確定概念", delegated: "委任事項", defined: "定義語", back: "戻る",
    mcp: "AI 連携 (MCP)", mcpIntro: "この法令コーパスを AI アシスタントから使うための MCP サーバー。検索・条文取得・Lean 定義の参照・規定の判定ができます。",
    mcpUrl: "サーバー URL", mcpHosted: "ホスト版に接続", mcpLocal: "ローカルで実行", mcpLocalIntro: "リポジトリをビルドし、stdio で起動します。",
    mcpClaudeDesktop: "Claude Desktop / claude.ai: 設定 → コネクタ → カスタムコネクタを追加 → 上の URL を貼り付け。",
    mcpOther: "その他のクライアント: 以下の設定を貼り付け。", copy: "コピー",
    ai: "AI アシスタント (自分のキーで)", aiIntro: "Anthropic API キーを入力すると、このページから直接 Claude を呼び出します。キーはタブを閉じるまでだけ保持され、ツール（検索・条文・判定）はすべてブラウザ内で実行されます。利用料金はご自身のキーに課金されます。",
    aiPlaceholder: "質問を入力（Ctrl+Enter で送信）", send: "送信", you: "あなた", aiNoKey: "API キーを入力してください。",
    instrumentKinds: { constitution: "憲法", act: "法律", cabinetOrder: "政令", ordinance: "府省令", rule: "規則", publicNotice: "告示", localOrdinance: "条例", adminGuidance: "行政指導", caseLaw: "判例" },
  },
  en: {
    footer: "Japanese law encoded in Lean 4; every definition is tied to an article, paragraph or item of the e-Gov XML.",
    laws: "Laws", rules: "Evaluable rules", decls: "declarations", vectors: "test cases",
    coverage: "coverage", cited: "cited", covered: "covered by parent", partial: "partly cited", none: "not encoded",
    unencoded: "not encoded", lean: "Lean", hide: "hide", notYet: "This provision is not encoded yet.",
    provision: "Provision", term: "Term", status: "Status", module: "Module", kind: "Kind",
    deps: "Depends on", usedBy: "Used by", source: "Lean source", form: "Evaluate",
    openForm: "Evaluate this rule", graph: "Dependency graph", noIr: "not evaluable",
    result: "Result", true_: "Applies (true)", false_: "Does not apply (false)", pending: "Pending — inputs needed",
    needed: "Waiting for input", consulted: "Rules consulted", unknown: "unknown", yes: "yes", no: "no",
    none: "none", some: "present", add: "add", remove: "remove", known: "enter", count: "items",
    open: "open-textured", delegated: "delegated", defined: "defined", back: "back",
    mcp: "AI integration (MCP)", mcpIntro: "An MCP server over this corpus lets an AI assistant search statutes, read provisions with citations, inspect the Lean, and evaluate rules.",
    mcpUrl: "Server URL", mcpHosted: "Connect to the hosted server", mcpLocal: "Run locally", mcpLocalIntro: "Build the repository and start it over stdio.",
    mcpClaudeDesktop: "Claude Desktop / claude.ai: Settings → Connectors → Add custom connector → paste the URL above.",
    mcpOther: "Other clients: paste this configuration.", copy: "copy",
    ai: "AI assistant (bring your own key)", aiIntro: "Enter an Anthropic API key and Claude is called directly from this page. The key lives only until the tab closes; the tools (search, provisions, evaluation) all run in the browser. Usage is billed to your key.",
    aiPlaceholder: "Ask a question (Ctrl+Enter to send)", send: "Send", you: "You", aiNoKey: "Enter an API key first.",
    instrumentKinds: { constitution: "Constitution", act: "Act", cabinetOrder: "Cabinet Order", ordinance: "Ordinance", rule: "Rule", publicNotice: "Public Notice", localOrdinance: "Local Ordinance", adminGuidance: "Administrative guidance", caseLaw: "Case law" },
  },
};
const t = (k) => T[LOCALE][k] ?? T.ja[k] ?? k;

const state = { index: null, corpus: null, wasm: null, laws: {}, byName: {}, shortNames: {}, usedBy: {}, terms: [] };

const $ = (sel, root = document) => root.querySelector(sel);
const el = (tag, attrs = {}, ...children) => {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "class") e.className = v;
    else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (v !== undefined && v !== null) e.setAttribute(k, v);
  }
  for (const c of children.flat()) if (c !== null && c !== undefined) e.append(c.nodeType ? c : document.createTextNode(String(c)));
  return e;
};
const esc = (s) => s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const shortName = (full) => full.split(".").pop();
const declHref = (name) => `#/decl/${encodeURIComponent(name)}`;
const lawHref = (lawId, path) => `#/law/${lawId}${path ? "/" + path : ""}`;
const termOf = (d) => d.term && (LOCALE !== "ja" && (d.term.translations.find(([l]) => l === LOCALE) || [])[1]) || (d.term && d.term.source) || null;

async function load() {
  const [index, corpusText] = await Promise.all([
    fetch("data/index.json").then((r) => r.json()),
    fetch("data/corpus.json").then((r) => r.text()),
  ]);
  state.index = index;
  state.corpus = JSON.parse(corpusText);
  for (const d of state.corpus.decls) {
    state.byName[d.name] = d;
    const s = shortName(d.name);
    (state.shortNames[s] ||= []).push(d.name);
    for (const dep of d.deps) (state.usedBy[dep] ||= []).push(d.name);
    if (d.term) state.terms.push([d.term.source, d.name]);
  }
  state.terms.sort((a, b) => b[0].length - a[0].length);
  try {
    await init();
    state.wasm = new Corpus(corpusText);
  } catch (e) {
    console.error(e);
    $("#status").textContent = "wasm unavailable: " + e;
  }
  $("[data-t=footer]").textContent = t("footer");
  window.addEventListener("hashchange", route);
  route();
}

async function law(lawId) {
  if (!state.laws[lawId]) state.laws[lawId] = await fetch(`data/law/${lawId}.json`).then((r) => r.json());
  return state.laws[lawId];
}

function route() {
  const parts = location.hash.replace(/^#\/?/, "").split("/").map(decodeURIComponent);
  const main = $("#main");
  main.innerHTML = "";
  const crumbs = [["#/", t("laws")]];
  const go = (p) => {
    p.then((node) => { main.innerHTML = ""; main.append(node); window.scrollTo(0, 0); })
     .catch((e) => { main.innerHTML = ""; main.append(el("pre", {}, String(e.stack || e))); });
  };
  if (!parts[0]) go(Promise.resolve(viewIndex()));
  else if (parts[0] === "law" && parts[1]) {
    crumbs.push([lawHref(parts[1]), parts[1]]);
    go(parts[2] ? viewArticle(parts[1], parts.slice(2).join("/")) : viewToc(parts[1]));
  } else if (parts[0] === "decl" && parts[1]) {
    crumbs.push([declHref(parts[1]), shortName(parts[1])]);
    go(Promise.resolve(viewDecl(parts[1])));
  } else if (parts[0] === "ai") {
    crumbs.push(["#/ai", t("ai")]);
    go(import("./ai.js").then((m) => m.view({ state, law, t }, el)));
  } else if (parts[0] === "mcp") {
    crumbs.push(["#/mcp", t("mcp")]);
    go(Promise.resolve(viewMcp()));
  } else if (parts[0] === "form" && parts[1]) {
    crumbs.push([declHref(parts[1]), shortName(parts[1])], [location.hash, t("form")]);
    go(Promise.resolve(viewForm(parts[1])));
  } else go(Promise.resolve(el("p", {}, "404")));
  $("#crumbs").replaceChildren(...crumbs.map(([h, l]) => el("a", { href: h }, l)));
}

// ---- index --------------------------------------------------------------

function coverageBar(counts) {
  const total = Object.values(counts).reduce((a, b) => a + b, 0) || 1;
  const bar = el("span", { class: "bar", title: ["cited", "covered", "partial", "none"].map((k) => `${t(k)}: ${counts[k] || 0}`).join(", ") });
  for (const k of ["cited", "covered", "partial"]) bar.append(el("span", { class: `s-${k}`, style: `width:${(100 * (counts[k] || 0)) / total}%` }));
  return bar;
}

function viewIndex() {
  const rows = state.index.instruments.map((i) =>
    el("tr", {},
      el("td", {}, el("a", { href: lawHref(i.law_id) }, i.title || i.law_id)),
      el("td", { class: "muted" }, i.kind ? t("instrumentKinds")[i.kind] : ""),
      el("td", { class: "muted" }, el("code", {}, i.revision_id)),
      el("td", {}, coverageBar(i.counts), " ", el("span", { class: "muted" }, `${i.counts.cited || 0}+${i.counts.covered || 0}/${Object.values(i.counts).reduce((a, b) => a + b, 0)}`)),
      el("td", {}, i.decls)));
  const rules = state.corpus.decls.filter((d) => d.ir && d.ir.function).map((d) =>
    el("li", {}, el("a", { href: declHref(d.name) }, shortName(d.name)), termOf(d) ? el("span", { class: "muted" }, ` — ${termOf(d)}`) : null,
      " ", el("a", { class: "pill", href: `#/form/${encodeURIComponent(d.name)}` }, t("form"))));
  return el("div", {},
    el("h1", {}, t("laws")),
    el("table", {}, el("thead", {}, el("tr", {}, el("th", {}, t("laws")), el("th"), el("th", {}, "e-Gov"), el("th", {}, t("coverage")), el("th", {}, t("decls")))), el("tbody", {}, rows)),
    el("p", { class: "muted" }, `${state.index.decls} ${t("decls")}, ${state.index.vectors} ${t("vectors")}`),
    el("h2", {}, t("rules")),
    el("ul", {}, rules),
    el("p", {}, el("a", { href: "#/ai" }, t("ai")), " · ", el("a", { href: "#/mcp" }, t("mcp"))));
}

// ---- MCP install --------------------------------------------------------

function viewMcp() {
  const url = el("input", { type: "url", size: "60", value: new URL("mcp", location.href.split("#")[0]).toString() });
  const out = el("div", {}, el("h1", {}, t("mcp")), el("p", {}, t("mcpIntro")));
  const links = el("p");
  const config = el("pre");
  const copyBtn = (text) => { const b = el("button", { class: "small", type: "button" }, t("copy")); b.addEventListener("click", () => navigator.clipboard.writeText(text())); return b; };
  const render = () => {
    const u = url.value.trim();
    const vscode = `vscode:mcp/install?${encodeURIComponent(JSON.stringify({ name: "horei", type: "http", url: u }))}`;
    const cursor = `cursor://anysphere.cursor-deeplink/mcp/install?name=horei&config=${btoa(JSON.stringify({ url: u }))}`;
    const claudeCode = `claude mcp add --transport http horei ${u}`;
    links.replaceChildren(
      el("a", { class: "lean-btn cited", href: vscode }, "VS Code"), " ",
      el("a", { class: "lean-btn cited", href: cursor }, "Cursor"), " ",
      el("code", {}, claudeCode), " ", copyBtn(() => claudeCode));
    config.textContent = JSON.stringify({ mcpServers: { horei: { type: "http", url: u } } }, null, 2);
  };
  url.addEventListener("input", render);
  render();
  const local = JSON.stringify({ mcpServers: { horei: { command: "horei-server", args: ["--data", "/path/to/site/data", "mcp-stdio"] } } }, null, 2);
  out.append(
    el("h2", {}, t("mcpHosted")),
    el("p", {}, el("label", {}, t("mcpUrl"), " ", url)),
    links,
    el("p", { class: "muted" }, t("mcpClaudeDesktop")),
    el("p", { class: "muted" }, t("mcpOther")), config,
    el("h2", {}, t("mcpLocal")),
    el("p", { class: "muted" }, t("mcpLocalIntro")),
    el("pre", {}, "nix build .#horei   # or: cargo build -p horei-server\ncargo run -p horei -- site    # writes site/data\nhorei-server --data site/data mcp-stdio"),
    el("pre", {}, local));
  return out;
}

// ---- statute ------------------------------------------------------------

function* walk(node, depth = 0) {
  yield [node, depth];
  for (const c of node.children || []) yield* walk(c, depth + 1);
}

async function viewToc(lawId) {
  const l = await law(lawId);
  const build = (node) => {
    const li = el("li", { class: node.path ? "" : "container" });
    const label = [node.title, node.caption].filter(Boolean).join("　") || node.tag;
    if (node.tag === "Article") {
      li.append(el("span", { class: `dot s-${node.status || "none"}` }), el("a", { href: lawHref(lawId, node.path) }, label));
      return li;
    }
    li.append(el("span", {}, label));
    const kids = (node.children || []).filter((c) => c.tag !== "Paragraph");
    if (kids.length) li.append(el("ul", {}, kids.map(build)));
    return li;
  };
  return el("div", { class: "toc" }, el("h1", {}, l.title), el("p", { class: "muted" }, l.law_num, " · ", el("code", {}, l.revision_id)),
    el("ul", {}, l.root.children.map(build)));
}

function linkTerms(text, exclude) {
  // Wrap occurrences of encoded terms in links to their definitions.
  const frag = document.createDocumentFragment();
  let i = 0;
  while (i < text.length) {
    let hit = null;
    for (const [term, name] of state.terms) {
      if (name !== exclude && text.startsWith(term, i)) { hit = [term, name]; break; }
    }
    if (hit) {
      frag.append(el("a", { class: "term-link", href: declHref(hit[1]), title: hit[1] }, hit[0]));
      i += hit[0].length;
    } else {
      let j = i + 1;
      while (j < text.length && !state.terms.some(([term]) => text.startsWith(term, j))) j++;
      frag.append(document.createTextNode(text.slice(i, j)));
      i = j;
    }
  }
  return frag;
}

function linkLean(source, self) {
  // «name» tokens that resolve to a declaration become links.
  const frag = document.createDocumentFragment();
  const re = /«[^»]+»/g;
  let last = 0, m;
  while ((m = re.exec(source))) {
    frag.append(document.createTextNode(source.slice(last, m.index)));
    const s = m[0];
    const cands = state.shortNames[s] || [];
    if (cands.length === 1 && cands[0] !== self) frag.append(el("a", { href: declHref(cands[0]) }, s));
    else frag.append(document.createTextNode(s));
    last = m.index + s.length;
  }
  frag.append(document.createTextNode(source.slice(last)));
  return frag;
}

function declCard(d) {
  return el("div", { class: "decl" },
    el("div", { class: "decl-head" }, el("a", { href: declHref(d.name) }, el("code", {}, d.name)), " ", el("span", { class: "pill" }, d.kind),
      d.ir && d.ir.function ? el("a", { class: "pill", href: `#/form/${encodeURIComponent(d.name)}` }, t("form")) : null),
    el("pre", {}, linkLean(d.source || d.type, d.name)));
}

async function viewArticle(lawId, path) {
  const l = await law(lawId);
  const article = path.split("/")[0];
  let node = null;
  for (const [n] of walk(l.root)) if (n.path === article) { node = n; break; }
  if (!node) return el("p", {}, "not found: " + path);
  const out = el("div", {}, el("h1", {}, l.title), el("p", { class: "muted" }, el("a", { href: lawHref(lawId) }, l.law_num)));
  out.append(renderArticle(lawId, node));
  setTimeout(() => { const target = document.getElementById(`p-${path}`); if (target) target.scrollIntoView(); }, 0);
  return out;
}

function renderArticle(lawId, node) {
  const render = (n) => {
    const wrap = el("div", { class: `elem ${n.status || ""}`, id: n.path ? `p-${n.path}` : null });
    const head = el("div", { class: "elem-head" });
    let panel = null;
    if (n.path) {
      panel = el("div", { class: "lean-panel", hidden: "" });
      const btn = el("button", { class: `lean-btn ${n.decls.length ? "cited" : "unencoded"}`, title: n.path },
        n.decls.length ? `${t("lean")} ${n.decls.length}` : t("unencoded"));
      btn.addEventListener("click", () => {
        if (!panel.hasChildNodes()) {
          if (n.decls.length) panel.append(...n.decls.map((name) => declCard(state.byName[name])));
          else panel.append(el("p", { class: "muted" }, t("notYet"), " ", el("code", {}, `@[provision "${n.path}"]`)));
        }
        panel.hidden = !panel.hidden;
      });
      head.append(btn);
    }
    const title = [n.title, n.caption].filter(Boolean).join("　");
    if (title) head.append(el("span", { class: "elem-title" }, title));
    if (n.text) head.append(el("span", {}, linkTerms(n.text)));
    if (n.path) head.append(el("a", { class: "anchor", href: lawHref(lawId, n.path) }, "§"));
    wrap.append(head);
    if (panel) wrap.append(panel);
    for (const c of n.children || []) wrap.append(render(c));
    return wrap;
  };
  return render(node);
}

// ---- declarations -------------------------------------------------------

function provisionLink(p) {
  const path = [p.article, p.paragraph, p.item, ...(p.subitems || [])].filter((x) => x !== null && x !== undefined).join("/");
  return el("a", { href: lawHref(p.instrument.lawId, path) }, `${p.instrument.title || p.instrument.lawId} ${path}`);
}

function graphSvg(name) {
  const deps = state.byName[name].deps, used = state.usedBy[name] || [];
  const rows = Math.max(deps.length, used.length, 1);
  const w = 900, rowH = 26, h = Math.max(rows * rowH + 20, 60), colW = 300;
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", `0 0 ${w} ${h}`); svg.setAttribute("class", "graph"); svg.style.width = "100%";
  const ns = (tag, attrs, text) => { const e = document.createElementNS("http://www.w3.org/2000/svg", tag); for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v); if (text) e.textContent = text; return e; };
  const box = (x, y, label, href, center) => {
    const g = ns("g", { class: center ? "center" : "" });
    const a = ns("a", { href });
    a.append(ns("rect", { x, y: y - 10, width: colW - 20, height: 20, rx: 3 }), ns("text", { x: x + 6, y: y + 4 }, label.length > 34 ? label.slice(0, 33) + "…" : label));
    g.append(a); svg.append(g); return g;
  };
  const cy = h / 2;
  deps.forEach((d, i) => { const y = 20 + i * rowH; box(0, y, shortName(d), declHref(d)); svg.append(ns("line", { x1: colW - 20, y1: y, x2: colW + 10, y2: cy })); });
  box(colW + 10, cy, shortName(name), declHref(name), true);
  used.forEach((d, i) => { const y = 20 + i * rowH; svg.append(ns("line", { x1: 2 * colW - 10, y1: cy, x2: 2 * colW + 20, y2: y })); box(2 * colW + 20, y, shortName(d), declHref(d)); });
  return svg;
}

function viewDecl(name) {
  const d = state.byName[name];
  if (!d) return el("p", {}, "unknown declaration " + name);
  const meta = el("div", { class: "decl-meta" });
  const row = (k, v) => meta.append(el("span", { class: "muted" }, k), el("span", {}, v));
  if (d.provision) row(t("provision"), provisionLink(d.provision));
  if (d.term) row(t("term"), el("span", {}, d.term.source, " ", ...d.term.translations.map(([l, s]) => el("span", { class: "pill" }, `${l}: ${s}`)), " ",
    el("span", { class: "pill" }, t(d.term.status === "openTextured" ? "open" : d.term.status))));
  row(t("kind"), el("span", {}, d.kind, " ", d.ir ? el("span", { class: "pill" }, Object.keys(d.ir)[0]) : d.irError ? el("span", { class: "pill", title: d.irError }, t("noIr")) : null));
  row(t("module"), el("code", {}, d.module + (d.range ? `:${d.range[0]}` : "")));
  const out = el("div", {}, el("h1", {}, el("code", {}, d.name)), meta);
  if (d.doc) out.append(el("p", {}, d.doc));
  if (d.ir && d.ir.function) out.append(el("p", {}, el("a", { class: "lean-btn cited", href: `#/form/${encodeURIComponent(name)}` }, t("openForm"))));
  if (d.irError) out.append(el("p", { class: "muted" }, t("noIr"), ": ", el("code", {}, d.irError)));
  out.append(el("h2", {}, t("source")), el("pre", {}, linkLean(d.source || d.type, name)));
  out.append(el("h2", {}, t("graph")), graphSvg(name));
  const list = (names) => el("ul", {}, names.map((n) => el("li", {}, el("a", { href: declHref(n) }, n), termOf(state.byName[n]) ? el("span", { class: "muted" }, ` — ${termOf(state.byName[n])}`) : null)));
  if (d.deps.length) out.append(el("h2", {}, t("deps")), list(d.deps));
  if (state.usedBy[name]) out.append(el("h2", {}, t("usedBy")), list(state.usedBy[name]));
  return out;
}

// ---- forms --------------------------------------------------------------

function viewForm(name) {
  const d = state.byName[name];
  if (!d) return el("p", {}, "unknown rule " + name);
  if (!state.wasm) return el("p", {}, "wasm unavailable");
  const schema = JSON.parse(state.wasm.form(name));
  const inputs = {}; // param name -> Value
  const out = el("div", { class: "form" }, el("h1", {}, el("code", {}, d.name)), d.doc ? el("p", {}, d.doc) : null,
    d.provision ? el("p", { class: "muted" }, provisionLink(d.provision)) : null);
  const result = el("div", { class: "result" });
  const fields = el("div");
  const refresh = () => {
    let r;
    try { r = JSON.parse(state.wasm.evaluate(name, JSON.stringify(inputs))); }
    catch (e) { result.className = "result"; result.replaceChildren(el("pre", {}, String(e))); return; }
    const needed = new Set(r.needed);
    for (const f of fields.querySelectorAll(".field")) f.classList.toggle("needed", needed.has(f.dataset.path));
    const v = r.value;
    const known = v && typeof v === "object" && "bool" in v;
    result.className = "result " + (known ? String(v.bool) : "");
    result.replaceChildren(
      el("h3", {}, t("result"), ": ", known ? (v.bool ? t("true_") : t("false_")) : t("pending")),
      !known && r.needed.length ? el("p", { class: "muted" }, t("needed"), ": ", r.needed.map((p, i) => [i ? ", " : "", el("code", {}, p)])) : null,
      el("p", { class: "muted" }, t("consulted"), ": ", r.consulted.map((c, i) => [i ? ", " : "", el("a", { href: declHref(c) }, shortName(c))])));
  };
  for (const f of schema) fields.append(renderField(f, f.name, (v) => { if (v === undefined) delete inputs[f.name]; else inputs[f.name] = v; refresh(); }));
  out.append(result, fields);
  setTimeout(refresh, 0);
  return out;
}

// Renders one input; `set(value)` receives a Value or undefined (unknown).
function renderField(f, path, set) {
  const kind = f.kind;
  const label = () => el("label", {}, f.name, f.doc ? el("span", { class: "doc" }, f.doc) : null);
  const wrap = el("div", { class: "field", "data-path": path });
  const choice = (opts, onchange) => {
    const s = el("select", {}, el("option", { value: "" }, t("unknown")), ...opts.map(([v, l]) => el("option", { value: v }, l)));
    s.addEventListener("change", () => onchange(s.value));
    return s;
  };
  if (kind === "bool") {
    wrap.append(label(), choice([["true", t("yes")], ["false", t("no")]], (v) => set(v === "" ? undefined : { bool: v === "true" })));
  } else if (kind === "nat") {
    const i = el("input", { type: "number", min: "0", step: "1" });
    i.addEventListener("input", () => set(i.value === "" ? undefined : { nat: Number(i.value) }));
    wrap.append(label(), i);
  } else if (kind === "date") {
    const i = el("input", { type: "date" });
    i.addEventListener("input", () => { const m = /^(\d+)-(\d+)-(\d+)$/.exec(i.value); set(m ? { date: { year: +m[1], month: +m[2], day: +m[3] } } : undefined); });
    wrap.append(label(), i);
  } else if (kind.enum) {
    wrap.append(label(), choice(kind.enum.ctors.map((c) => [c.name, c.doc ? `${c.name} — ${c.doc}` : c.name]), (v) => set(v === "" ? undefined : { ctor: { ty: kind.enum.ty, name: v } })));
  } else if (kind.option) {
    let inner = undefined;
    const sub = el("div", { class: "list-items", hidden: "" });
    wrap.append(label(), choice([["none", t("none")], ["some", t("some")]], (v) => {
      sub.hidden = v !== "some";
      if (v === "") set(undefined); else if (v === "none") set("none"); else set({ some: inner === undefined ? "unknown" : inner });
    }), sub);
    sub.append(renderField(kind.option.inner, path + "?", (v) => { inner = v; if (!sub.hidden) set({ some: v === undefined ? "unknown" : v }); }));
  } else if (kind.list) {
    const items = []; // Values
    const list = el("div", { class: "list-items", hidden: "" });
    let known = false;
    const emit = () => set(known ? { list: items.map((v) => (v === undefined ? "unknown" : v)) } : undefined);
    const addBtn = el("button", { class: "small", type: "button" }, `+ ${t("add")}`);
    const redraw = () => {
      list.replaceChildren();
      items.forEach((_, i) => {
        const row = el("div", {});
        const rm = el("button", { class: "small", type: "button" }, `− ${t("remove")}`);
        rm.addEventListener("click", () => { items.splice(i, 1); redraw(); emit(); });
        row.append(rm, renderField({ ...kind.list.elem, name: `${f.name}[${i}]` }, `${path}[${i}]`, (v) => { items[i] = v; emit(); }));
        list.append(row);
      });
      list.append(addBtn);
    };
    addBtn.addEventListener("click", () => { items.push(undefined); redraw(); emit(); });
    wrap.append(label(), choice([["known", t("known")]], (v) => { known = v === "known"; list.hidden = !known; emit(); }), list);
    redraw();
  } else if (kind.record) {
    const fields = {};
    const fs = el("fieldset", {}, el("legend", {}, f.name, " ", el("span", { class: "muted" }, kind.record.ty)), f.doc ? el("span", { class: "doc" }, f.doc) : null);
    const emit = () => set({ record: { ty: kind.record.ty, fields } });
    for (const sub of kind.record.fields) fs.append(renderField(sub, `${path}.${sub.name}`, (v) => { if (v === undefined) delete fields[sub.name]; else fields[sub.name] = v; emit(); }));
    wrap.append(fs);
    setTimeout(emit, 0);
  }
  return wrap;
}

load().catch((e) => { $("#main").replaceChildren(el("pre", {}, String(e.stack || e))); });
