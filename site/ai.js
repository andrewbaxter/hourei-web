// Bring-your-own-key assistant. Calls the Anthropic API directly from the
// browser with the user's key; tools run locally against the loaded corpus and
// the wasm interpreter, so nothing but the conversation leaves the page.
//
// The SDK is fetched from esm.sh at a pinned version only when this page is
// opened. Keys live in sessionStorage and die with the tab.

const SDK_URL = "https://esm.sh/@anthropic-ai/sdk@1.17.0";
const MODELS = ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5", "claude-fable-5-1"];
const MAX_ITERATIONS = 12;

const INPUT_FORMAT = `Inputs are keyed by parameter name. Values: {"bool":true}, {"nat":5}, {"date":{"year":2026,"month":12,"day":4}}, "none", {"some":V}, {"list":[V,...]}, {"ctor":{"ty":T,"name":N}}, {"record":{"ty":T,"fields":{F:V,...}}}. Omit a parameter or field, or pass "unknown", for inputs you do not know; the result then lists the inputs that still matter under "needed" instead of a value.`;

export function tools(env) {
  // env: { state, law(lawId) → Promise<lawJson>, t }
  const { state } = env;
  const prov = (d) => d.provision && { law_id: d.provision.instrument.lawId, path: [d.provision.article, d.provision.paragraph, d.provision.item, ...(d.provision.subitems || [])].filter((x) => x !== null && x !== undefined).join("/") };
  const defs = [
    { name: "list_laws", description: "Laws in the corpus with e-Gov IDs, pinned revision and how many elements are encoded.", input_schema: { type: "object", properties: {} },
      run: async () => state.index.instruments },
    { name: "list_rules", description: "Rules that can be evaluated: name, provision cited, term and translations.", input_schema: { type: "object", properties: {} },
      run: async () => state.corpus.decls.filter((d) => d.ir && d.ir.function).map((d) => ({ name: d.name, provision: prov(d), term: d.term, doc: d.doc })) },
    { name: "search", description: "Search statute text (titles, captions, sentences) and declarations (names, terms, translations, docstrings). Returns provisions with citation paths and declarations with names.",
      input_schema: { type: "object", required: ["query"], properties: { query: { type: "string" }, limit: { type: "integer", default: 20 } } },
      run: async ({ query, limit = 20 }) => {
        const q = String(query || "").toLowerCase().trim();
        if (!q) return [];
        const hits = [];
        for (const d of state.corpus.decls) {
          const fields = [d.name, d.term?.source, ...(d.term?.translations || []).map(([, s]) => s), d.doc].filter(Boolean);
          const f = fields.find((x) => x.toLowerCase().includes(q));
          if (f) hits.push({ kind: "declaration", name: d.name, provision: prov(d), snippet: f });
        }
        for (const i of state.index.instruments) {
          const l = await env.law(i.law_id);
          const walk = (n) => {
            if (hits.length >= limit) return;
            const hit = [n.title, n.caption, n.text].filter(Boolean).find((x) => x.toLowerCase().includes(q));
            if (hit && n.path) hits.push({ kind: "provision", law_id: i.law_id, path: n.path, snippet: hit, status: n.status, decls: n.decls });
            (n.children || []).forEach(walk);
          };
          walk(l.root);
        }
        return hits.slice(0, limit);
      } },
    { name: "get_provision", description: "One element of a law by citation path (e.g. law_id 356AC0000000059, path 52_61_5/1/1/3): its text, children, and the declarations that encode it.",
      input_schema: { type: "object", required: ["law_id", "path"], properties: { law_id: { type: "string" }, path: { type: "string" }, depth: { type: "integer", default: 2 } } },
      run: async ({ law_id, path, depth = 2 }) => {
        const l = await env.law(law_id);
        const find = (n) => (n.path === path ? n : (n.children || []).map(find).find(Boolean));
        const node = find(l.root);
        if (!node) throw new Error(`no element ${path} in ${law_id}`);
        const trim = (n, d) => ({ ...n, children: d > 0 ? (n.children || []).map((c) => trim(c, d - 1)) : undefined });
        const declarations = state.corpus.decls.filter((d) => { const p = prov(d); return p && p.law_id === law_id && p.path === path; })
          .map((d) => ({ name: d.name, kind: d.kind, term: d.term, doc: d.doc, evaluable: !!(d.ir && d.ir.function) }));
        return { law_id, title: l.title, revision_id: l.revision_id, element: trim(node, depth), declarations, link: `#/law/${law_id}/${path}` };
      } },
    { name: "get_declaration", description: "A Lean declaration by full name: citation, term, docstring, Lean source, IR, dependencies and the declarations using it.",
      input_schema: { type: "object", required: ["name"], properties: { name: { type: "string" } } },
      run: async ({ name }) => {
        const d = state.byName[name];
        if (!d) throw new Error(`unknown declaration ${name}; use search`);
        return { ...d, usedBy: state.usedBy[name] || [], citation: prov(d), link: `#/decl/${encodeURIComponent(name)}` };
      } },
    { name: "get_form", description: "The inputs a rule needs, as a tree of typed fields with docstrings.",
      input_schema: { type: "object", required: ["rule"], properties: { rule: { type: "string" } } },
      run: async ({ rule }) => JSON.parse(state.wasm.form(rule)) },
    { name: "evaluate", description: `Evaluate a rule. ${INPUT_FORMAT}`,
      input_schema: { type: "object", required: ["rule"], properties: { rule: { type: "string" }, inputs: { type: "object", additionalProperties: true } } },
      run: async ({ rule, inputs = {} }) => JSON.parse(state.wasm.evaluate(rule, JSON.stringify(inputs))) },
  ];
  return defs;
}

function systemPrompt(env) {
  const laws = env.state.index.instruments.map((i) => `${i.title} (law_id ${i.law_id}, revision ${i.revision_id})`).join("; ");
  return `You are the assistant of a Japanese-law explorer whose statutes are encoded in Lean 4, one definition per provision. Laws loaded: ${laws}.
Answer from the tools, not from memory: search or get_provision for statute text, get_declaration for the Lean, get_form then evaluate to decide a rule on given facts. Every legal statement must cite law_id and path and give the link as "#/law/<law_id>/<path>"; declarations link as "#/decl/<name>". When evaluate returns "needed", ask the user for exactly those inputs. Say when something is not encoded yet rather than guessing. Reply in the user's language; keep Japanese statutory terms in Japanese with a gloss. The user is currently viewing ${location.hash || "#/"}.`;
}

export function view(env, el) {
  const { t } = env;
  const key = el("input", { type: "password", size: "40", placeholder: "sk-ant-…", value: sessionStorage.getItem("anthropic-key") || "" });
  const model = el("select", {}, ...MODELS.map((m) => el("option", { value: m }, m)));
  model.value = sessionStorage.getItem("anthropic-model") || MODELS[0];
  const log = el("div", { class: "chat" });
  const input = el("textarea", { rows: "3", cols: "70", placeholder: t("aiPlaceholder") });
  const send = el("button", { class: "small", type: "button" }, t("send"));
  const status = el("span", { class: "muted" });
  const messages = [];
  let client = null, Anthropic = null;
  const toolDefs = tools(env);

  const bubble = (role, text) => { const b = el("div", { class: `msg ${role}` }, el("span", { class: "muted" }, role === "user" ? t("you") : "Claude"), el("div", { class: "body" })); b.querySelector(".body").append(...linkify(text, el)); log.append(b); log.scrollTop = log.scrollHeight; return b; };

  async function ensureClient() {
    const k = key.value.trim();
    if (!k) throw new Error(t("aiNoKey"));
    sessionStorage.setItem("anthropic-key", k);
    sessionStorage.setItem("anthropic-model", model.value);
    if (!Anthropic) Anthropic = (await import(SDK_URL)).default;
    if (!client || client._key !== k) { client = new Anthropic({ apiKey: k, dangerouslyAllowBrowser: true }); client._key = k; }
    return client;
  }

  async function turn(userText) {
    const c = await ensureClient();
    messages.push({ role: "user", content: userText });
    bubble("user", userText);
    send.disabled = true;
    try {
      for (let i = 0; i < MAX_ITERATIONS; i++) {
        const b = bubble("assistant", "");
        const body = b.querySelector(".body");
        let text = "";
        const stream = c.messages.stream({
          model: model.value,
          max_tokens: 16000,
          system: systemPrompt(env),
          tools: toolDefs.map(({ name, description, input_schema }) => ({ name, description, input_schema })),
          messages,
        });
        stream.on("text", (delta) => { text += delta; body.textContent = text; log.scrollTop = log.scrollHeight; });
        const message = await stream.finalMessage();
        body.replaceChildren(...linkify(text, el));
        if (!text) b.remove();
        messages.push({ role: "assistant", content: message.content });
        if (message.stop_reason === "end_turn" || message.stop_reason === "refusal") break;
        if (message.stop_reason === "max_tokens") { status.textContent = "max_tokens"; break; }
        if (message.stop_reason === "pause_turn") continue;
        const uses = message.content.filter((x) => x.type === "tool_use");
        if (!uses.length) break;
        const results = [];
        for (const u of uses) {
          const def = toolDefs.find((d) => d.name === u.name);
          const note = el("div", { class: "muted tool" }, `⚙ ${u.name}(${JSON.stringify(u.input).slice(0, 120)})`);
          log.append(note);
          try {
            if (!def) throw new Error(`unknown tool ${u.name}`);
            const out = await def.run(u.input || {});
            results.push({ type: "tool_result", tool_use_id: u.id, content: JSON.stringify(out) });
          } catch (e) {
            results.push({ type: "tool_result", tool_use_id: u.id, is_error: true, content: String(e.message || e) });
          }
        }
        messages.push({ role: "user", content: results });
      }
      status.textContent = "";
    } catch (e) {
      if (Anthropic && e instanceof Anthropic.APIError) status.textContent = `${e.status || ""} ${e.message}`;
      else status.textContent = String(e.message || e);
      // Drop a dangling user turn so the next send is well-formed.
      if (messages.length && messages[messages.length - 1].role === "user") messages.pop();
    } finally {
      send.disabled = false;
    }
  }

  const go = () => { const v = input.value.trim(); if (!v) return; input.value = ""; turn(v); };
  send.addEventListener("click", go);
  input.addEventListener("keydown", (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) go(); });

  return el("div", { class: "ai" },
    el("h1", {}, t("ai")),
    el("p", { class: "muted" }, t("aiIntro")),
    el("p", {}, el("label", {}, "API key ", key), " ", el("label", {}, "model ", model)),
    log,
    el("p", {}, input, " ", send, " ", status));
}

function linkify(text, el) {
  // "#/law/…" and "#/decl/…" references become links; everything else is text.
  const out = [];
  const re = /#\/(?:law|decl|form)\/[^\s)）」、。,]+/g;
  let last = 0, m;
  while ((m = re.exec(text))) {
    out.push(document.createTextNode(text.slice(last, m.index)));
    out.push(el("a", { href: m[0] }, m[0]));
    last = m.index + m[0].length;
  }
  out.push(document.createTextNode(text.slice(last)));
  return out;
}
