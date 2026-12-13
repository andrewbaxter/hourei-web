// Bring-your-own-key assistant: owns the Anthropic SDK call and the tool-use
// loop. The Rust application builds the UI and provides the tools
// (window.horeiAi.start(opts)); nothing but the conversation leaves the page.
//
// The SDK is fetched from esm.sh at a pinned version only when a message is
// sent. Keys live in sessionStorage and die with the tab.

const SDK_URL = "https://esm.sh/@anthropic-ai/sdk@1.17.0";
const MAX_ITERATIONS = 12;

/**
 * @param {{
 *   key: HTMLInputElement, model: HTMLSelectElement, log: HTMLElement, input: HTMLTextAreaElement,
 *   send: HTMLButtonElement, status: HTMLElement, system: string, tools: string,
 *   callTool: (name: string, inputJson: string) => Promise<string>,
 *   makeMessage: (role: string, text: string) => HTMLElement,
 *   makeToolNote: (text: string) => HTMLElement,
 *   makeLink: (href: string) => HTMLElement,
 *   noKeyMessage: string,
 * }} opts
 */
function start(opts) {
  const tools = JSON.parse(opts.tools);
  /** @type {any[]} */
  const messages = [];
  /** @type {any} */ let Anthropic = null;
  /** @type {any} */ let client = null;
  /** @type {string | null} */ let clientKey = null;

  const linkify = (el, text) => {
    el.textContent = "";
    const re = /#\/(?:law|concept|decl|form)\/[^\s)）」、。,]+/g;
    let last = 0;
    for (const m of text.matchAll(re)) {
      el.append(document.createTextNode(text.slice(last, m.index)), opts.makeLink(m[0]));
      last = m.index + m[0].length;
    }
    el.append(document.createTextNode(text.slice(last)));
  };
  const bubble = (role, text) => {
    const b = opts.makeMessage(role, text);
    opts.log.append(b);
    opts.log.scrollTop = opts.log.scrollHeight;
    return b;
  };
  const body = (b) => b.querySelector(".body") || b;

  async function ensureClient() {
    const k = opts.key.value.trim();
    if (!k) throw new Error(opts.noKeyMessage);
    sessionStorage.setItem("anthropic-key", k);
    sessionStorage.setItem("anthropic-model", opts.model.value);
    if (!Anthropic) Anthropic = (await import(SDK_URL)).default;
    if (!client || clientKey !== k) {
      client = new Anthropic({ apiKey: k, dangerouslyAllowBrowser: true });
      clientKey = k;
    }
    return client;
  }

  async function turn(userText) {
    const c = await ensureClient();
    messages.push({ role: "user", content: userText });
    bubble("user", userText);
    opts.send.disabled = true;
    try {
      for (let i = 0; i < MAX_ITERATIONS; i++) {
        const b = bubble("assistant", "");
        let text = "";
        const stream = c.messages.stream({
          model: opts.model.value,
          max_tokens: 16000,
          system: opts.system,
          tools,
          messages,
        });
        stream.on("text", (delta) => {
          text += delta;
          body(b).textContent = text;
          opts.log.scrollTop = opts.log.scrollHeight;
        });
        const message = await stream.finalMessage();
        if (text) linkify(body(b), text);
        else b.remove();
        messages.push({ role: "assistant", content: message.content });
        if (message.stop_reason === "end_turn" || message.stop_reason === "refusal") break;
        if (message.stop_reason === "max_tokens") {
          opts.status.textContent = "max_tokens";
          break;
        }
        if (message.stop_reason === "pause_turn") continue;
        const uses = message.content.filter((x) => x.type === "tool_use");
        if (!uses.length) break;
        const results = [];
        for (const u of uses) {
          opts.log.append(opts.makeToolNote(`⚙ ${u.name}(${JSON.stringify(u.input).slice(0, 120)})`));
          try {
            results.push({
              type: "tool_result",
              tool_use_id: u.id,
              content: await opts.callTool(u.name, JSON.stringify(u.input || {})),
            });
          } catch (e) {
            results.push({
              type: "tool_result",
              tool_use_id: u.id,
              is_error: true,
              content: String(e?.message || e),
            });
          }
        }
        messages.push({ role: "user", content: results });
      }
      opts.status.textContent = "";
    } catch (e) {
      if (Anthropic && e instanceof Anthropic.APIError) opts.status.textContent = `${e.status || ""} ${e.message}`;
      else opts.status.textContent = String(e?.message || e);
      if (messages.length && messages[messages.length - 1].role === "user") messages.pop();
    } finally {
      opts.send.disabled = false;
    }
  }

  const go = () => {
    const v = opts.input.value.trim();
    if (!v) return;
    opts.input.value = "";
    turn(v);
  };
  opts.send.addEventListener("click", go);
  opts.input.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) go();
  });
}

/** @type {any} */ (window).horeiAi = { start };
