/// <reference path="style_export.d.ts" />
// Mock pages for reviewing the presentation layer without data, wasm or a
// server: open index_test.html#<page>. Pages: #index #toc #article #concept #form
// #mcp #ai #search #atoms. Each page is built from the same components the Rust
// application uses, with sample content.
document.addEventListener("DOMContentLoaded", () => {
  /** @type {Presentation} */
  const p = /** @type {any} */ (window).horeiPresentation;
  const txt = (s) => p.leafText({ text: s }).root;
  const code = (s) => p.leafCodeInline({ text: s }).root;
  const link = (text, href) => p.leafLink({ text, href }).root;
  const stack = (children) => p.contStack({ children }).root;
  const pages = {
    index: () => {
      const bar = (c) =>
        p.contInline({
          children: [
            p.leafCoverageBar({ cited: c[0], covered: c[1], partial: c[2], none: c[3], title: "coverage" }).root,
            txt(" "),
            p.leafPill({ text: `${c[0]}+${c[1]}/${c.reduce((a, b) => a + b)}` }).root,
          ],
        }).root;
      return stack([
        p.pageTitle({ title: "法令" }).root,
        p.contTable({
          headers: ["法令", "", "e-Gov", "符号化率", "定義"],
          rows: [
            [
              link("銀行法", "#"),
              txt("法律"),
              code("356AC0000000059_20260812_508AC0000000064"),
              bar([25, 34, 3, 1584]),
              txt("41"),
            ],
            [
              link("銀行法施行令", "#"),
              txt("政令"),
              code("357CO0000000040_20260525_507CO0000000244"),
              bar([0, 0, 0, 580]),
              txt("0"),
            ],
            [
              link("銀行法施行規則", "#"),
              txt("府省令"),
              code("357M50000040010_20260930_508M60000002086"),
              bar([0, 0, 0, 4230]),
              txt("0"),
            ],
          ],
        }).root,
        p.leafNote({ text: "41 定義, 26 検証ケース" }).root,
        p.contPar({
          children: [link("AI アシスタント (自分のキーで)", "#ai"), txt(" · "), link("AI 連携 (MCP)", "#mcp")],
        }).root,
      ]);
    },
    toc: () => {
      const art = (status, label) =>
        p.contTocNode({
          label: p.contInline({ children: [p.leafStatusDot({ status }).root, link(label, "#article")] }).root,
          children: [],
          container: false,
        }).root;
      return stack([
        p.pageTitle({
          title: "銀行法",
          subtitle: p.contInline({
            children: [txt("昭和五十六年法律第五十九号"), txt(" · "), code("356AC0000000059_20260812_508AC0000000064")],
          }).root,
        }).root,
        p.contTocRoot({
          children: [
            p.contTocNode({
              label: txt("第一章　総則"),
              terms: p.contDetails({
                summary: "用語集 (2)",
                body: stack([
                  p.leafTermCard({
                    term: "銀行",
                    translation: "bank",
                    href: "#concept",
                    status: "defined",
                    statusLabel: "定義あり",
                  }).root,
                  p.leafTermCard({
                    term: "銀行業",
                    translation: "banking business",
                    href: "#concept",
                    status: "defined",
                    statusLabel: "定義あり",
                  }).root,
                ]),
                open: true,
              }).root,
              container: true,
              children: [art("partial", "第一条　（目的）"), art("cited", "第二条　（定義等）")],
            }).root,
            p.contTocNode({
              label: txt("第七章の六　電子決済等代行業"),
              container: true,
              children: [
                art("cited", "第五十二条の六十一の二　（登録）"),
                art("covered", "第五十二条の六十一の三　（登録の申請）"),
                art("none", "第五十二条の六十一の四　（登録の実施）"),
              ],
            }).root,
          ],
        }).root,
      ]);
    },
    article: () => {
      const text = (s) =>
        p.contInline({
          children: [
            txt(s.slice(0, 6)),
            p.leafTermLink({ text: "電子決済等代行業者", href: "#concept", title: "«銀行法».«電子決済等代行業者»" })
              .root,
            txt("（"),
            p.leafRefLink({ text: "第五十二条の六十一の三", href: "#article", title: "銀行法 52_61_3" }).root,
            txt("）"),
            txt(s.slice(6)),
          ],
        }).root;
      const panel = p.contLeanPanel({}).root;
      panel.classList.remove(p.classHidden({}).value);
      panel.append(
        p.contDeclCard({
          header: [
            link("«銀行法».«登録義務を満たす»", "#concept"),
            p.leafPill({ text: "def" }).root,
            p.leafPillLink({ text: "判定フォーム", href: "#form" }).root,
          ],
          body: p.leafCodeBlock({
            children: [
              txt('@[provision "52_61_2/1"]\ndef '),
              link("«登録義務を満たす»", "#concept"),
              txt(
                " (p : «者») : Prop :=\n  «電子決済等代行業» p.«営む行為» → p.«第五十二条の六十一の二の登録を受けている»",
              ),
            ],
          }).root,
        }).root,
      );
      const pills = [
        p.leafPillLink({ text: "一部をなす «登録義務»", href: "#concept" }).root,
        p.leafPillLink({ text: "委任先 銀行法施行規則 34_64_2", href: "#concept" }).root,
        p.leafPill({ text: "未定の入力" }).root,
        p.leafPillLink({ text: "検証ケース 3", href: "#concept" }).root,
      ];
      const el = (status, title, s, count, children = [], withPanel = false, selected = false) =>
        p.contStatuteElement({
          pills: withPanel ? pills : [],
          selected,
          titleHref: title ? "#article" : undefined,
          status,
          id: undefined,
          title,
          text: s ? text(s) : undefined,
          button: p.inputProvisionButton({
            status,
            count,
            path: "52_61_2/1",
            label: status === "none" ? "未符号化" : `Lean: ${status}`,
          }).root,
          anchor: p.leafAnchor({ href: "#" }).root,
          panel: withPanel ? panel : undefined,
          children,
        }).root;
      return stack([
        p.pageTitle({ title: "銀行法", subtitle: link("昭和五十六年法律第五十九号", "#toc") }).root,
        p.contStatuteElement({
          status: "partial",
          titleHref: "#article",
          pills: [],
          selected: false,
          title: "第五十二条の六十一の二　（登録）",
          children: [
            el(
              "cited",
              "",
              "　　　　　　電子決済等代行業は、内閣総理大臣の登録を受けた者でなければ、営むことができない。",
              1,
              [],
              true,
            ),
            el(
              "none",
              "２",
              "　　　　　　前項の登録を受けようとする者は、内閣府令で定めるところにより、申請書を提出しなければならない。",
              0,
              [
                el("none", "一", "　　　　　　商号、名称又は氏名", 0, [], false, true),
                el("none", "二", "　　　　　　法人であるときは、その役員の氏名", 0),
              ],
            ),
          ],
          button: p.inputProvisionButton({
            status: "partial",
            count: 0,
            path: "52_61_2",
            label: "Lean: 一部引用",
          }).root,
          anchor: p.leafAnchor({ href: "#" }).root,
        }).root,
      ]);
    },
    concept: () =>
      stack([
        p.pageTitle({
          title: "登録の拒否",
          subtitle: p.contInline({
            children: [
              code("«銀行法».«登録拒否事由»"),
              txt(" "),
              p.leafPill({ text: "function" }).root,
              p.leafPill({ text: "法律" }).root,
            ],
          }).root,
        }).root,
        p.leafTermCard({
          term: "登録の拒否",
          translation: "refusal of registration",
          href: "#concept",
          status: "defined",
          statusLabel: "定義語",
        }).root,
        p.contPar({
          children: [
            txt(
              "第五十二条の六十一の五第一項: 登録申請者が各号のいずれかに該当するとき、又は申請書等に重要事項の虚偽記載若しくは重要事実の記載欠落があるときは、登録を拒否しなければならない。",
            ),
          ],
        }).root,
        p.contPar({ children: [p.leafActionLink({ text: "この規定を判定する", href: "#form" }).root] }).root,
        p.contSection({
          title: "定める条項",
          body: stack([
            p.leafQuote({
              cite: link("銀行法 52_61_5/1", "#article"),
              text: "内閣総理大臣は、登録申請者が次の各号のいずれかに該当するときは、その登録を拒否しなければならない。",
            }).root,
            p.leafQuote({
              cite: link("銀行法 52_61_5/1/1", "#article"),
              text: "法人でない者",
              note: p.contInline({ children: [txt("経由 "), code("«第一号該当»")] }).root,
            }).root,
          ]),
        }).root,
        p.contSection({
          title: "委任先の定め",
          body: p.contLinkList({
            hrefs: ["#concept"],
            texts: ["財産的基礎"],
            notes: ["銀行法施行規則 34_64_6"],
            pillTexts: ["一部"],
            pillHrefs: [""],
          }).root,
        }).root,
        p.contSection({
          title: "使っている概念",
          body: p.contLinkList({
            hrefs: ["#", "#"],
            texts: ["登録申請者", "役員"],
            notes: ["銀行法 52_61_3/1", "銀行法 2/18"],
            pillTexts: ["", ""],
            pillHrefs: ["", ""],
          }).root,
        }).root,
        p.contSection({
          title: "この概念を使う概念 (3)",
          body: stack([
            p.contDetails({
              summary: "銀行法 52_61_5 (2)",
              open: true,
              body: p.contLinkList({
                hrefs: ["#", "#"],
                texts: ["登録を拒否されない", "拒否の通知"],
                notes: ["銀行法 52_61_5/1", "銀行法 52_61_5/2"],
                pillTexts: ["", ""],
                pillHrefs: ["", ""],
              }).root,
            }).root,
            p.contDetails({
              summary: "銀行法 52_61_17 (1)",
              open: false,
              body: p.contLinkList({
                hrefs: ["#"],
                texts: ["登録の取消し"],
                notes: ["銀行法 52_61_17/1"],
                pillTexts: [""],
                pillHrefs: [""],
              }).root,
            }).root,
          ]),
        }).root,
        p.contSection({
          title: "検証ケース",
          body: p.contPar({
            children: [
              code("#vector «登録拒否事由» (date 2026 4 1) {…} ↦ true"),
              txt(" "),
              p.leafPillLink({ text: "この規定を判定する", href: "#form" }).root,
            ],
          }).root,
        }).root,
        p.contSection({
          title: "Lean ソース",
          body: p.leafCodeBlock({
            children: [
              txt("def «登録拒否事由» («基準日» : Date) (x : «登録申請者») : Prop :=\n  "),
              link("«第一号該当»", "#"),
              txt(" «基準日» x ∨\n  "),
              link("«第二号該当»", "#"),
              txt(" «基準日» x ∨ …"),
            ],
          }).root,
        }).root,
        p.leafNote({ text: "Law.L356AC0000000059.Art52_61:349" }).root,
      ]),
    form: () => {
      const sel = (labels, unknownLabel) => p.inputSelect({ values: labels, labels, unknownLabel }).root;
      const field = (name, doc, control, path, needed, terms = [], source) => {
        const f = p.contFormField({ name, doc, terms, source, control, path }).root;
        if (needed) f.classList.add(p.classNeeded({}).value);
        return f;
      };
      const term = (t, translation, status, statusLabel, note) =>
        p.leafTermCard({
          term: t,
          translation,
          href: "#concept",
          status,
          statusLabel,
          cite: link("民法 33", "#"),
          note,
        }).root;
      const editor = p.contListEditor({ addLabel: "追加" });
      editor.items.append(
        p.contListRow({
          removeLabel: "削除",
          body: p.contFieldset({
            legend: "役員[0]",
            tag: "«銀行法».«自然人»",
            path: "x.役員[0]",
            children: [
              field(
                "破産手続開始の決定を受けて復権を得ない",
                "第二号ロ（２）: 破産手続開始の決定を受けて復権を得ない者又は外国の法令上これに相当する者。",
                sel(["はい", "いいえ"], "未入力"),
                "x.役員[0].破産",
                true,
              ),
              field(
                "拘禁刑以上の刑の執行終了等の日",
                "第二号ロ（３）",
                p.contControlGroup({
                  children: [sel(["なし", "あり"], "未入力"), p.inputText({ kind: "date", size: 0 }).root],
                }).root,
                "x.役員[0].刑",
                false,
              ),
            ],
          }).root,
        }).root,
      );
      return stack([
        p.pageTitle({ title: "«銀行法».«登録拒否事由»", subtitle: link("銀行法 52_61_5/1", "#article") }).root,
        p.leafResultBox({
          state: "unknown",
          title: "結果: 追加の情報が必要です",
          lines: [
            p.contInline({ children: [txt("次の質問: "), code("基準日"), txt(", "), code("x.人.種別")] }).root,
            txt("+9 件の入力が結論に関わる可能性があります"),
            p.contInline({ children: [txt("参照した規定: "), link("«登録拒否事由»", "#")] }).root,
          ],
        }).root,
        p.leafResultBox({
          state: "true",
          title: "結果: 該当する（真）",
          lines: [
            p.contInline({
              children: [txt("参照した規定: "), link("«登録拒否事由»", "#"), txt(", "), link("«第二号該当»", "#")],
            }).root,
          ],
        }).root,
        p.leafResultBox({ state: "false", title: "結果: 該当しない（偽）", lines: [] }).root,
        p.leafResultBox({ state: "value", title: "結果: 0", lines: [] }).root,
        p.leafResultBox({ state: "na", title: "結果: 符号化済みの規則では対象外", lines: [] }).root,
        field("基準日", undefined, p.inputText({ kind: "date", size: 0 }).root, "基準日", true),
        p.leafNote({ text: "結論を左右しうる質問だけを表示します。前の回答に依存する質問は、その回答の後に現れます。" })
          .root,
        p.contFieldset({
          legend: "x",
          tag: "«銀行法».«登録申請者»",
          path: "x",
          doc: "登録申請者に関する事実（第五十二条の六十一の五第一項の判断に必要なもの）。",
          children: [
            field(
              "種別",
              "個人、法人（外国法人を除く。）、外国法人の別。",
              sel(["個人", "内国法人", "外国法人"], "未入力"),
              "x.人.種別",
              true,
              [
                term(
                  "法人",
                  "juridical person",
                  "external",
                  "外部用語",
                  "これを用いる法令には定義がない用語。根拠となる法令が未符号化のため直接お尋ねします。",
                ),
                term("外国法人", "foreign juridical person", "external", "外部用語"),
              ],
              p.contInline({ children: [txt("質問の出所: "), link("«民法».«人»", "#concept"), code(".種別")] }).root,
            ),
            field(
              "内閣府令で定める基準に適合する財産的基礎を有する",
              "第一号イ",
              sel(["はい", "いいえ"], "未入力"),
              "x.財産的基礎",
              true,
              [
                term(
                  "内閣府令で定める基準に適合する財産的基礎",
                  "financial basis meeting the standards",
                  "delegated",
                  "委任事項",
                  "他の法令（政令・府省令）に委任されており、委任先が未符号化のため直接お尋ねします。",
                ),
              ],
            ),
            field(
              "役員",
              "第二号ロ: 役員。",
              p.contControlGroup({ children: [sel(["入力する"], "未入力"), editor.root] }).root,
              "x.役員",
              false,
            ),
          ],
        }).root,
        p.contPar({ children: [p.inputButton({ text: "すべての入力を表示", primary: false }).root] }).root,
      ]);
    },
    mcp: () =>
      stack([
        p.pageTitle({ title: "AI 連携 (MCP)" }).root,
        p.contPar({ children: [txt("この法令コーパスを AI アシスタントから使うための MCP サーバー。")] }).root,
        p.contSection({
          title: "ホスト版に接続",
          body: stack([
            p.contPar({
              children: [
                p.leafLabelled({
                  label: "サーバー URL",
                  control: p.inputText({ kind: "url", value: "https://example.org/mcp", size: 60 }).root,
                }).root,
              ],
            }).root,
            p.contPar({
              children: [
                p.leafActionLink({ text: "VS Code", href: "#" }).root,
                txt(" "),
                p.leafActionLink({ text: "Cursor", href: "#" }).root,
                txt(" "),
                code("claude mcp add --transport http horei https://example.org/mcp"),
              ],
            }).root,
            p.leafNote({
              text: "Claude Desktop / claude.ai: 設定 → コネクタ → カスタムコネクタを追加 → 上の URL を貼り付け。",
            }).root,
            p.leafPre({
              text: '{\n  "mcpServers": { "horei": { "type": "http", "url": "https://example.org/mcp" } }\n}',
            }).root,
          ]),
        }).root,
      ]),
    ai: () => {
      const log = stack([]);
      log.classList.add(p.classChatLog({}).value);
      const msg = (role, who, text) => {
        const body = txt(text);
        return p.leafChatMessage({ role, who, body }).root;
      };
      log.append(
        msg("user", "あなた", "外国法人が日本に代表者を置かずに登録を申請したら？"),
        p.leafChatToolNote({ text: '⚙ search({"query":"代表者"})' }).root,
        msg(
          "assistant",
          "Claude",
          "第五十二条の六十一の五第一項第二号イにより登録は拒否されます。#/law/356AC0000000059/52_61_5/1/2",
        ),
      );
      return stack([
        p.pageTitle({ title: "AI アシスタント (自分のキーで)" }).root,
        p.leafNote({ text: "Anthropic API キーを入力すると、このページから直接 Claude を呼び出します。" }).root,
        p.contChat({
          controls: [
            p.leafLabelled({
              label: "API key",
              control: p.inputText({ kind: "password", placeholder: "sk-ant-…", size: 40 }).root,
            }).root,
            p.leafLabelled({
              label: "model",
              control: p.inputSelect({ values: ["claude-opus-5-5"], labels: ["claude-opus-5-5"] }).root,
            }).root,
          ],
          log,
          input: p.inputTextArea({ placeholder: "質問を入力（Ctrl+Enter で送信）", rows: 3 }).root,
          send: p.inputButton({ text: "送信", primary: true }).root,
          status: p.leafText({ text: "" }).root,
        }).root,
      ]);
    },
    search: () => {
      const hit = (context, label, text, pill) => {
        const [lb, lm, la] = label;
        const [tb, tm, ta] = text || ["", "", ""];
        return p.leafSearchHit({
          href: "#article",
          context,
          labelBefore: lb,
          labelMark: lm,
          labelAfter: la,
          textBefore: tb,
          textMark: tm,
          textAfter: ta,
          pill,
        }).root;
      };
      return stack([
        p.contPar({ children: [txt("検索範囲: 銀行法 · "), link("すべての法令を検索", "#search")] }).root,
        p.contSection({
          title: "名前",
          body: stack([
            hit("銀行法 › 第七章の六　電子決済等代行業 › 第一節　通則", ["第五十二条の六十一の二　（", "登録", "）"]),
            hit(
              "銀行法 › 第一章　総則 › 第二条　（定義等） › ２２",
              ["電子決済等代行業者", "", ""],
              [
                "第二条第二十二項: 電子決済等代行業者とは、第五十二条の六十一の二の",
                "登録",
                "を受けて電子決済等代行業を営む者をいう。",
              ],
              "定義",
            ),
          ]),
        }).root,
        p.contSection({
          title: "本文",
          body: stack([
            hit(
              "銀行法 › 第七章の六　電子決済等代行業 › 第一節　通則 › 第五十二条の六十一の二　（登録）",
              ["１", "", ""],
              ["電子決済等代行業は、内閣総理大臣の", "登録", "を受けた者でなければ、営むことができない。"],
            ),
            p.contPar({ children: [p.inputButton({ text: "さらに表示", primary: false }).root] }).root,
          ]),
        }).root,
      ]);
    },
    atoms: () =>
      stack([
        p.pageTitle({ title: "Atoms", subtitle: txt("every small component, side by side") }).root,
        p.contPar({
          children: [
            p.inputButton({ text: "button", primary: false }).root,
            txt(" "),
            p.inputButton({ text: "primary", primary: true }).root,
            txt(" "),
            p.leafActionLink({ text: "action link", href: "#" }).root,
            txt(" "),
            ...["cited", "covered", "partial", "none"].flatMap((status) => [
              p.inputProvisionButton({ status, count: 3, path: "2/21", label: `Lean: ${status}` }).root,
              txt(" "),
            ]),
          ],
        }).root,
        p.contPar({
          children: [
            p.leafPill({ text: "pill" }).root,
            p.leafPillLink({ text: "pill link", href: "#" }).root,
            link("link", "#"),
            txt(" "),
            p.leafTermLink({ text: "term link", href: "#", title: "t" }).root,
            txt(" "),
            p.leafRefLink({ text: "reference link", href: "#", title: "t" }).root,
            txt(" "),
            p.leafMark({ text: "search match" }).root,
            txt(" "),
            p.leafEdit({ inserted: false, text: "struck" }).root,
            p.leafEdit({ inserted: true, text: "inserted" }).root,
            txt(" "),
            code("code"),
            txt(" "),
            p.leafAnchor({ href: "#" }).root,
          ],
        }).root,
        p.contPar({
          children: ["cited", "covered", "partial", "none"].flatMap((s) => [
            p.leafStatusDot({ status: s }).root,
            txt(`${s} `),
          ]),
        }).root,
        p.leafCoverageBar({ cited: 1, covered: 2, partial: 1, none: 6, title: "" }).root,
        ...[
          ["defined", "定義語"],
          ["open", "不確定概念"],
          ["delegated", "委任事項"],
          ["external", "外部用語"],
        ].map(
          ([status, statusLabel]) =>
            p.leafTermCard({
              term: "用語",
              translation: "term",
              href: "#",
              status,
              statusLabel,
              cite: link("銀行法 2/21", "#"),
              note: status === "defined" ? undefined : "この用語が直接尋ねられる理由。",
            }).root,
        ),
        p.leafPre({ text: "pre\n  block" }).root,
      ]),
  };
  const page = location.hash.replace("#", "") || "index";
  const build = pages[page];
  if (!build) throw new Error(`no mock page ${page}; one of ${Object.keys(pages).join(", ")}`);
  const crumbs = [link("法令", "#index"), link(page, `#${page}`)];
  const bar = p.contViewBar({
    dateLabel: "基準日",
    date: p.inputText({ kind: "date", value: "2026-12-05", size: 0 }).root,
    billsLabel: "法案",
    bills: [
      p.inputCheck({ label: "銀行法の一部を改正する法律案", checked: true }).root,
      p.inputCheck({ label: "資金決済法改正案", checked: false }).root,
    ],
    summary: "成立済みの法令 + 法案: 銀行法の一部を改正する法律案",
    detail: "変更 8 · 廃止 1",
    warning: page === "conflict" ? "この組み合わせは同時に適用できません" : undefined,
  }).root;
  const search = p.inputSearch({
    placeholder: "検索",
    value: page === "search" ? "登録" : "",
    clearLabel: "検索をやめる",
  }).root;
  document.body.append(
    p.pageMain({
      crumbs,
      search,
      status: txt(""),
      bar,
      body: build(),
      footer: "Lean 4 で符号化した日本法。",
      footerLinkText: "GitHub",
      footerLinkHref: "#",
    }).root,
  );
  window.addEventListener("hashchange", () => location.reload());
});
