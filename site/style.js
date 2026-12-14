/// <reference path="style_export.d.ts" />
// Presentation layer: every visual component the explorer uses, with its CSS
// defined next to it. The Rust application (crates/explorer) calls these
// through window.horeiPresentation and only ever wires behaviour onto the
// elements they return. index_test.html renders them with mock data.
//
// Conventions: cont* lays out children, leaf* shows one thing, input* collects
// input, page* frames a screen, class* exposes a state class name.
{
  // ---- plumbing ------------------------------------------------------------

  const globalStyle = new CSSStyleSheet();
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, globalStyle];
  const seen = new Set();

  /** A stable, readable identifier derived from a label. */
  const uniq = (label) => `h_${label.replace(/[^a-zA-Z0-9_-]/g, "_")}`;

  /** Insert rules `.id<suffix> { ... }`; each value is a function receiving the rule's style. */
  const ss = (id, rules) => {
    if (seen.has(id)) return id;
    seen.add(id);
    for (const [suffix, fn] of Object.entries(rules)) {
      const sel = suffix.startsWith("@") ? null : `.${id}${suffix}`;
      if (sel) {
        const i = globalStyle.insertRule(`${sel}{}`, globalStyle.cssRules.length);
        fn(/** @type {CSSStyleRule} */ (globalStyle.cssRules[i]).style);
      } else {
        // "@media (...)": nested rule for the same class
        const i = globalStyle.insertRule(`${suffix}{.${id}{}}`, globalStyle.cssRules.length);
        fn(/** @type {CSSStyleRule} */ (/** @type {CSSMediaRule} */ (globalStyle.cssRules[i]).cssRules[0]).style);
      }
    }
    return id;
  };

  /** A CSS variable on :root, returned as var(--id). */
  const v = (id, value) => {
    globalStyle.insertRule(`:root{--${id}:${value}}`, globalStyle.cssRules.length);
    return `var(--${id})`;
  };
  /** A CSS variable with light and dark values. */
  const vs = (id, light, dark) => {
    globalStyle.insertRule(
      `@media (prefers-color-scheme: light){:root{--${id}:${light}}}`,
      globalStyle.cssRules.length,
    );
    globalStyle.insertRule(
      `@media not (prefers-color-scheme: light){:root{--${id}:${dark}}}`,
      globalStyle.cssRules.length,
    );
    return `var(--${id})`;
  };

  /**
   * Create an element with properties, styles and children.
   * @param {string} tag
   * @param {Record<string, any>} [props]
   * @param {{ styles_?: string[], children_?: (Node | string | null | undefined)[] }} [opts]
   * @returns {HTMLElement}
   */
  const e = (tag, props = {}, { styles_ = [], children_ = [] } = {}) => {
    const el = document.createElement(tag);
    for (const [k, val] of Object.entries(props)) {
      if (val === undefined || val === null) continue;
      if (k === "className") el.className = val;
      else if (k in el) el[k] = val;
      else el.setAttribute(k, val);
    }
    for (const s of styles_) el.classList.add(s);
    for (const c of children_) if (c) el.append(c);
    return el;
  };

  // ---- tokens --------------------------------------------------------------

  const varCFg = vs(uniq("c_fg"), "#1b1b1b", "#e8e8e8");
  const varCBg = vs(uniq("c_bg"), "#ffffff", "#141414");
  const varCMuted = vs(uniq("c_muted"), "#6a6a6a", "#9a9a9a");
  const varCLine = vs(uniq("c_line"), "#e2e2e2", "#333333");
  const varCAccent = vs(uniq("c_accent"), "#2456a4", "#8ab4f8");
  const varCSurface = vs(uniq("c_surface"), "rgba(127,127,127,.08)", "rgba(127,127,127,.14)");
  const varCCited = v(uniq("c_cited"), "#2e7d32");
  const varCCovered = v(uniq("c_covered"), "#7cb342");
  const varCPartial = v(uniq("c_partial"), "#f9a825");
  const varCNone = vs(uniq("c_none"), "#c8c8c8", "#444444");
  const varCTrue = vs(uniq("c_true"), "#e6f4ea", "#1e3a24");
  const varCFalse = vs(uniq("c_false"), "#fdecea", "#4a1f1b");
  const varCNeeded = vs(uniq("c_needed"), "#fff3cd", "#4a3f1a");
  const varCBad = vs(uniq("c_bad"), "#b3261e", "#f2b8b5");
  const varFBody = v(uniq("f_body"), 'system-ui, "Hiragino Sans", "Noto Sans CJK JP", "Yu Gothic", sans-serif');
  const varFMono = v(uniq("f_mono"), 'ui-monospace, "SFMono-Regular", Menlo, Consolas, monospace');
  const pXS = "0.15rem",
    pS = "0.35rem",
    pM = "0.75rem",
    pL = "1.25rem";
  const radius = "4px";
  const statusColor = { cited: varCCited, covered: varCCovered, partial: varCPartial, none: varCNone };

  // Base document styles (one rule set, applied to body by pageMain).
  const classBody = ss(uniq("body"), {
    "": (s) => {
      s.margin = "0";
      s.color = varCFg;
      s.background = varCBg;
      s.fontFamily = varFBody;
      s.lineHeight = "1.6";
    },
    " a": (s) => {
      s.color = varCAccent;
      s.textDecoration = "none";
    },
    " code": (s) => {
      s.fontFamily = varFMono;
      s.fontSize = ".92em";
    },
    " h1": (s) => {
      s.fontSize = "1.5rem";
      s.margin = `${pM} 0`;
    },
    " h2": (s) => {
      s.fontSize = "1.2rem";
      s.marginTop = "2rem";
    },
    " h3": (s) => {
      s.fontSize = "1.05rem";
      s.margin = `0 0 ${pS} 0`;
    },
    " button, & input, & select, & textarea": (s) => {
      s.font = "inherit";
    },
  });

  /** @type {Presentation} */
  const presentation = /** @type {any} */ ({});

  // ---- icons ---------------------------------------------------------------

  // Material Symbols, cut down to the glyphs site/icons.json names (icons.js,
  // generated from the same file, gives their codepoints). The font sits next
  // to this script, so it is found wherever the site puts its assets.
  const iconFont = new FontFace(
    "horei-icons",
    `url(${new URL("icons.woff2", /** @type {HTMLScriptElement} */ (document.currentScript).src)})`,
    { display: "block" },
  );
  document.fonts.add(iconFont);
  iconFont.load().catch(() => {});
  const classIcon = ss(uniq("icon"), {
    "": (s) => {
      s.fontFamily = "horei-icons";
      s.fontWeight = "normal";
      s.fontStyle = "normal";
      s.fontSize = "1.25em";
      s.lineHeight = "1";
      s.display = "inline-block";
      s.verticalAlign = "-0.25em";
      s.userSelect = "none";
      s.fontVariationSettings = "'FILL' 0";
    },
  });
  const classIconFilled = ss(uniq("icon_filled"), {
    "": (s) => {
      s.fontVariationSettings = "'FILL' 1";
    },
  });
  /** @param {keyof typeof horeiIcons} name @param {boolean} [filled] */
  const icon = (name, filled = false) =>
    e(
      "span",
      { textContent: horeiIcons[name], "aria-hidden": "true" },
      { styles_: [classIcon, ...(filled ? [classIconFilled] : [])] },
    );
  /**
   * How a coverage status looks, by shape as well as colour: the circle fills as more of the
   * statement is cited.
   * @type {Record<string, [keyof typeof horeiIcons, boolean]>}
   */
  const statusIcon = {
    cited: ["circle", true],
    covered: ["arrow_circle_up", false],
    partial: ["contrast", false],
    none: ["radio_button_unchecked", false],
  };
  const statusIconOf = (status) => statusIcon[status] || statusIcon.none;

  // ---- page frame ----------------------------------------------------------

  // The repository link at the right end of the header: the GitHub mark (Octicons mark-github,
  // MIT), drawn inline since the icon font has no brand logos.
  const sourceLink = (href) => {
    const ns = "http://www.w3.org/2000/svg";
    const svg = document.createElementNS(ns, "svg");
    svg.setAttribute("viewBox", "0 0 16 16");
    svg.setAttribute("width", "20");
    svg.setAttribute("height", "20");
    svg.setAttribute("aria-hidden", "true");
    const path = document.createElementNS(ns, "path");
    path.setAttribute("fill", "currentColor");
    path.setAttribute(
      "d",
      "M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z",
    );
    svg.append(path);
    return e(
      "a",
      { href, title: "GitHub", "aria-label": "GitHub" },
      {
        styles_: [
          ss(uniq("page_source"), {
            "": (s) => {
              s.color = varCMuted;
              s.alignSelf = "center";
              s.display = "inline-flex";
            },
            ":hover": (s) => {
              s.color = varCFg;
            },
          }),
        ],
        children_: [svg],
      },
    );
  };

  presentation.pageMain = (args) => {
    document.body.classList.add(classBody);
    const header = e(
      "header",
      {},
      {
        styles_: [
          ss(uniq("page_header"), {
            "": (s) => {
              s.display = "flex";
              s.flexWrap = "wrap";
              s.gap = `${pS} ${pL}`;
              s.alignItems = "baseline";
              s.padding = `${pS} ${pM}`;
              s.borderBottom = `1px solid ${varCLine}`;
            },
            " nav a": (s) => {
              s.marginRight = pS;
            },
            " nav span": (s) => {
              s.marginRight = pS;
            },
          }),
        ],
        children_: [
          e(
            "nav",
            {},
            {
              children_: args.crumbs.flatMap((c, i) =>
                i ? [e("span", { textContent: "›" }, { styles_: [classMuted] }), c] : [c],
              ),
            },
          ),
          args.search,
          e(
            "span",
            {},
            {
              styles_: [
                classMuted,
                ss(uniq("page_status"), {
                  "": (s) => {
                    s.marginLeft = "auto";
                    s.fontSize = ".85rem";
                  },
                }),
              ],
              children_: [args.status],
            },
          ),
          sourceLink(args.sourceHref),
        ],
      },
    );
    const main = e(
      "main",
      {},
      {
        styles_: [
          ss(uniq("page_main"), {
            "": (s) => {
              s.maxWidth = "64rem";
              s.margin = "0 auto";
              s.padding = pM;
            },
          }),
        ],
        children_: [args.body],
      },
    );
    return { root: e("div", {}, { children_: [header, args.bar ?? null, main] }) };
  };

  // ---- search ----------------------------------------------------------------

  // The search box. The clear button shows only while there is text (pure CSS:
  // it follows an input whose placeholder is not shown).
  presentation.inputSearch = (args) => {
    const input = e("input", {
      type: "text",
      role: "searchbox",
      placeholder: args.placeholder,
      value: args.value,
      "aria-label": args.placeholder,
      autocomplete: "off",
      spellcheck: false,
    });
    const clear = e("button", {
      type: "button",
      textContent: "×",
      title: args.clearLabel,
      "aria-label": args.clearLabel,
    });
    return {
      root: e(
        "span",
        { role: "search" },
        {
          styles_: [
            ss(uniq("search"), {
              "": (s) => {
                s.display = "inline-flex";
                s.alignItems = "center";
                s.flex = "1 1 16rem";
                s.maxWidth = "28rem";
                s.border = `1px solid ${varCLine}`;
                s.borderRadius = radius;
                s.background = varCBg;
              },
              ":focus-within": (s) => {
                s.borderColor = varCAccent;
              },
              " > input": (s) => {
                s.flex = "1";
                s.minWidth = "0";
                s.border = "none";
                s.outline = "none";
                s.background = "transparent";
                s.color = varCFg;
                s.padding = `${pXS} ${pS}`;
              },
              " > button": (s) => {
                s.border = "none";
                s.background = "transparent";
                s.color = varCMuted;
                s.cursor = "pointer";
                s.fontSize = "1.1rem";
                s.lineHeight = "1";
                s.padding = `0 ${pS}`;
              },
              " > button:hover": (s) => {
                s.color = varCFg;
              },
              " > input:placeholder-shown + button": (s) => {
                s.visibility = "hidden";
              },
            }),
          ],
          children_: [input, clear],
        },
      ),
      input,
      clear,
    };
  };
  const classMark = ss(uniq("search_mark"), {
    "": (s) => {
      s.background = varCNeeded;
      s.color = "inherit";
      s.borderRadius = "2px";
    },
  });
  /** before, marked, after as text nodes and a <mark>. */
  const marked = (before, mark, after) => [
    document.createTextNode(before),
    mark ? e("mark", { textContent: mark }, { styles_: [classMark] }) : null,
    document.createTextNode(after),
  ];
  presentation.leafSearchHit = (args) => ({
    root: e(
      "div",
      {},
      {
        styles_: [
          ss(uniq("search_hit"), {
            "": (s) => {
              s.padding = `${pS} 0`;
              s.borderBottom = `1px solid ${varCLine}`;
            },
            " > .ctx": (s) => {
              s.display = "block";
              s.fontSize = ".8rem";
              s.color = varCMuted;
            },
            " > a": (s) => {
              s.fontWeight = "600";
              s.textDecoration = "none";
            },
            " > .text": (s) => {
              s.display = "block";
              s.fontSize = ".9rem";
            },
          }),
        ],
        children_: [
          args.context ? e("span", { className: "ctx", textContent: args.context }) : null,
          args.pill ? e("span", { textContent: args.pill }, { styles_: [classPill] }) : null,
          e("a", { href: args.href }, { children_: marked(args.labelBefore, args.labelMark, args.labelAfter) }),
          args.textMark
            ? e("span", { className: "text" }, { children_: marked(args.textBefore, args.textMark, args.textAfter) })
            : null,
        ],
      },
    ),
  });

  // The state of the law being shown. Sits under the header on every page, so
  // a reader always sees which law they are reading.
  presentation.contViewBar = (args) => ({
    root: e(
      "div",
      {},
      {
        styles_: [
          ss(uniq("view_bar"), {
            "": (s) => {
              s.display = "flex";
              s.flexWrap = "wrap";
              s.gap = `${pXS} ${pL}`;
              s.alignItems = "baseline";
              s.padding = `${pS} ${pM}`;
              s.borderBottom = `1px solid ${varCLine}`;
              s.fontSize = ".9rem";
            },
            " > strong": (s) => {
              s.flexBasis = "100%";
            },
          }),
        ],
        children_: [
          e("strong", { textContent: args.summary }),
          args.detail
            ? e(
                "span",
                { textContent: args.detail },
                {
                  styles_: [
                    classMuted,
                    ss(uniq("view_bar_wide"), {
                      "": (s) => {
                        s.flexBasis = "100%";
                      },
                    }),
                  ],
                },
              )
            : null,
          args.warning
            ? e(
                "span",
                { textContent: args.warning, role: "alert" },
                {
                  styles_: [
                    ss(uniq("view_bar_warning"), {
                      "": (s) => {
                        s.flexBasis = "100%";
                        s.color = varCBad;
                      },
                    }),
                  ],
                },
              )
            : null,
          e(
            "label",
            {},
            {
              styles_: [
                ss(uniq("view_bar_label"), {
                  "": (s) => {
                    s.display = "inline-flex";
                    s.gap = pS;
                    s.alignItems = "baseline";
                  },
                }),
              ],
              children_: [document.createTextNode(args.dateLabel), args.date],
            },
          ),
          args.bills.length
            ? e(
                "span",
                {},
                {
                  styles_: [
                    ss(uniq("view_bar_bills"), {
                      "": (s) => {
                        s.display = "inline-flex";
                        s.flexWrap = "wrap";
                        s.gap = `${pXS} ${pM}`;
                        s.alignItems = "baseline";
                      },
                    }),
                  ],
                  children_: [e("span", { textContent: args.billsLabel }, { styles_: [classMuted] }), ...args.bills],
                },
              )
            : null,
        ],
      },
    ),
  });
  presentation.inputCheck = (args) => {
    const input = e("input", { type: "checkbox", checked: args.checked });
    return {
      root: e(
        "label",
        {},
        {
          styles_: [
            ss(uniq("check"), {
              "": (s) => {
                s.display = "inline-flex";
                s.gap = pXS;
                s.alignItems = "baseline";
              },
            }),
          ],
          children_: [input, document.createTextNode(args.label)],
        },
      ),
      input,
    };
  };

  presentation.pageTitle = (args) => ({
    root: e(
      "div",
      {},
      {
        children_: [
          e("h1", { textContent: args.title }),
          args.subtitle ? e("p", {}, { styles_: [classMuted], children_: [args.subtitle] }) : null,
        ],
      },
    ),
  });

  presentation.contSection = (args) => ({
    root: e("section", {}, { children_: [e("h2", { textContent: args.title }), args.body] }),
  });
  presentation.contPar = (args) => ({ root: e("p", {}, { children_: args.children }) });
  presentation.contInline = (args) => ({ root: e("span", {}, { children_: args.children }) });
  presentation.contControlGroup = (args) => ({
    root: e(
      "div",
      {},
      {
        styles_: [
          ss(uniq("control_group"), {
            "": (s) => {
              s.display = "flex";
              s.flexDirection = "column";
              s.gap = pXS;
              s.alignItems = "flex-start";
            },
          }),
        ],
        children_: args.children,
      },
    ),
  });
  presentation.contStack = (args) => ({
    root: e(
      "div",
      {},
      {
        styles_: [
          ss(uniq("stack"), {
            "": (s) => {
              s.display = "flex";
              s.flexDirection = "column";
              s.gap = pS;
            },
          }),
        ],
        children_: args.children,
      },
    ),
  });

  // ---- text and links -----------------------------------------------------

  const classMuted = ss(uniq("muted"), {
    "": (s) => {
      s.color = varCMuted;
    },
  });
  presentation.leafText = (args) => ({ root: e("span", { textContent: args.text }) });
  presentation.leafNote = (args) => ({ root: e("p", { textContent: args.text }, { styles_: [classMuted] }) });
  presentation.leafLink = (args) => ({ root: e("a", { href: args.href, textContent: args.text, title: args.title }) });
  // A reference from statute text to a definition. Links are never underlined: the accent colour
  // marks them, and the tooltip says what they lead to.
  presentation.leafTermLink = (args) => ({
    root: e("a", { href: args.href, textContent: args.text, title: args.title }),
  });
  // A reference from statute text to another provision.
  presentation.leafRefLink = (args) => ({
    root: e("a", { href: args.href, textContent: args.text, title: args.title }),
  });
  // A search match inside statute text.
  presentation.leafMark = (args) => ({ root: e("mark", { textContent: args.text }) });
  // Text a view inserts into, or strikes from, the base text.
  presentation.leafEdit = (args) => ({
    root: e(
      args.inserted ? "ins" : "del",
      { textContent: args.text },
      {
        styles_: [
          ss(uniq("edit"), {
            "": (s) => {
              s.textDecorationThickness = "1px";
            },
          }),
          ss(uniq(args.inserted ? "edit_ins" : "edit_del"), {
            "": (s) => {
              s.background = args.inserted ? varCTrue : varCFalse;
            },
          }),
        ],
      },
    ),
  });
  presentation.leafAnchor = (args) => ({
    root: e(
      "a",
      { href: args.href, textContent: "§" },
      {
        styles_: [
          ss(uniq("anchor"), {
            "": (s) => {
              s.color = varCMuted;
              s.textDecoration = "none";
              s.marginLeft = pS;
              s.fontSize = ".8rem";
            },
          }),
        ],
      },
    ),
  });
  const classPill = ss(uniq("pill"), {
    "": (s) => {
      s.display = "inline-block";
      s.fontSize = ".75rem";
      s.padding = `0 ${pS}`;
      s.borderRadius = radius;
      s.background = varCSurface;
      s.marginRight = pXS;
      s.lineHeight = "1.5";
      s.verticalAlign = "middle";
    },
  });
  presentation.leafPill = (args) => ({
    root: e("span", { textContent: args.text, title: args.title }, { styles_: [classPill] }),
  });
  presentation.leafPillLink = (args) => ({
    root: e(
      "a",
      { href: args.href, textContent: args.text },
      {
        styles_: [
          classPill,
          ss(uniq("pill_link"), {
            "": (s) => {
              s.textDecoration = "none";
              s.border = `1px solid ${varCLine}`;
            },
            ":hover": (s) => {
              s.borderColor = varCAccent;
            },
          }),
        ],
      },
    ),
  });
  const varCExternal = vs(uniq("c_external"), "#6a3fa0", "#c5a3f0");
  const varCDelegated = vs(uniq("c_delegated"), "#9a5b00", "#f0b860");
  const termStatusColor = { open: varCDelegated, delegated: varCDelegated, external: varCExternal };
  presentation.leafTermCard = (args) => {
    const status = e("span", { textContent: args.statusLabel }, { styles_: [classPill] });
    if (termStatusColor[args.status]) {
      status.style.color = termStatusColor[args.status];
      status.style.border = `1px solid ${termStatusColor[args.status]}`;
      status.style.background = "transparent";
    }
    return {
      root: e(
        "span",
        {},
        {
          styles_: [
            ss(uniq("term_card"), {
              "": (s) => {
                s.display = "block";
                s.fontSize = ".85rem";
                s.margin = `${pXS} 0`;
                s.paddingLeft = pS;
                s.borderLeft = `2px solid ${varCLine}`;
              },
              " > .head": (s) => {
                s.display = "flex";
                s.gap = pS;
                s.alignItems = "baseline";
                s.flexWrap = "wrap";
              },
              " > .head > a.term": (s) => {
                s.fontWeight = "600";
              },
            }),
          ],
          children_: [
            e(
              "span",
              { className: "head" },
              {
                children_: [
                  e("a", { className: "term", href: args.href, textContent: args.term }),
                  args.translation ? e("span", { textContent: args.translation }, { styles_: [classMuted] }) : null,
                  status,
                  args.cite,
                ],
              },
            ),
            args.note
              ? e(
                  "span",
                  { textContent: args.note },
                  {
                    styles_: [
                      classMuted,
                      ss(uniq("term_note"), {
                        "": (s) => {
                          s.display = "block";
                        },
                      }),
                    ],
                  },
                )
              : null,
          ],
        },
      ),
    };
  };
  presentation.leafCodeInline = (args) => ({ root: e("code", { textContent: args.text }) });
  const classPre = ss(uniq("pre"), {
    "": (s) => {
      s.background = varCSurface;
      s.padding = pM;
      s.overflowX = "auto";
      s.borderRadius = radius;
      s.fontFamily = varFMono;
      s.fontSize = ".92em";
      s.whiteSpace = "pre";
    },
  });
  presentation.leafCodeBlock = (args) => ({ root: e("pre", {}, { styles_: [classPre], children_: args.children }) });
  presentation.leafPre = (args) => ({ root: e("pre", { textContent: args.text }, { styles_: [classPre] }) });

  // ---- buttons -------------------------------------------------------------

  const classButton = ss(uniq("button"), {
    "": (s) => {
      s.fontSize = ".85rem";
      s.padding = `${pXS} ${pM}`;
      s.border = `1px solid ${varCLine}`;
      s.borderRadius = radius;
      s.background = "transparent";
      s.color = varCFg;
      s.cursor = "pointer";
      s.whiteSpace = "nowrap";
      s.textDecoration = "none";
      s.display = "inline-block";
      s.lineHeight = "1.6";
    },
    ":hover": (s) => {
      s.borderColor = varCAccent;
    },
    ":disabled": (s) => {
      s.opacity = ".5";
      s.cursor = "default";
    },
  });
  const classButtonPrimary = ss(uniq("button_primary"), {
    "": (s) => {
      s.borderColor = varCAccent;
      s.color = varCAccent;
    },
  });
  presentation.inputButton = (args) => ({
    root: e(
      "button",
      { type: "button", textContent: args.text },
      { styles_: [classButton, ...(args.primary ? [classButtonPrimary] : [])] },
    ),
  });
  // A navigational call to action (opens a form, installs a connector): looks like a button, is a link.
  presentation.leafActionLink = (args) => ({
    root: e("a", { href: args.href, textContent: args.text }, { styles_: [classButton, classButtonPrimary] }),
  });
  // The per-element toggle that reveals the Lean behind a provision, or says there is none yet.
  // The per-element marker in the gutter: its coverage as an icon, and the toggle that reveals the
  // Lean behind the element. The label says both, for the tooltip and screen readers.
  presentation.inputProvisionButton = (args) => {
    const [name, filled] = statusIconOf(args.status);
    const root = e(
      "button",
      { type: "button", title: `${args.label} â ${args.path}`, "aria-label": args.label },
      {
        styles_: [
          ss(uniq("provision_marker"), {
            "": (s) => {
              s.background = "transparent";
              s.border = "none";
              s.padding = `0 ${pXS}`;
              s.cursor = "pointer";
              s.font = "inherit";
              s.whiteSpace = "nowrap";
            },
            ":hover": (s) => {
              s.filter = "brightness(0.8)";
            },
            " > .count": (s) => {
              s.fontSize = ".7rem";
              s.marginLeft = "1px";
            },
          }),
        ],
        children_: [
          icon(name, filled),
          args.count > 1 ? e("span", { className: "count", textContent: String(args.count) }) : null,
        ],
      },
    );
    root.style.color = args.status === "none" ? varCMuted : statusColor[args.status];
    return { root };
  };

  // ---- data display -------------------------------------------------------

  presentation.leafCoverageBar = (args) => {
    const total = args.cited + args.covered + args.partial + args.none || 1;
    const seg = (n, color) =>
      Object.assign(e("span"), { style: `display:block;height:100%;width:${(100 * n) / total}%;background:${color}` });
    return {
      root: e(
        "span",
        { title: args.title },
        {
          styles_: [
            ss(uniq("bar"), {
              "": (s) => {
                s.display = "inline-flex";
                s.width = "12rem";
                s.height = ".6rem";
                s.borderRadius = "3px";
                s.overflow = "hidden";
                s.verticalAlign = "middle";
                s.background = varCNone;
              },
            }),
          ],
          children_: [seg(args.cited, varCCited), seg(args.covered, varCCovered), seg(args.partial, varCPartial)],
        },
      ),
    };
  };
  // A coverage status in a list (the table of contents): the gutter marker's icon, not a button.
  presentation.leafStatusDot = (args) => {
    const [name, filled] = statusIconOf(args.status);
    const root = icon(name, filled);
    root.style.color = args.status === "none" ? varCMuted : statusColor[args.status];
    root.style.marginRight = pS;
    return { root };
  };
  presentation.contTable = (args) => ({
    root: e(
      "table",
      {},
      {
        styles_: [
          ss(uniq("table"), {
            "": (s) => {
              s.borderCollapse = "collapse";
            },
            " td, & th": (s) => {
              s.padding = `${pXS} ${pM}`;
              s.borderBottom = `1px solid ${varCLine}`;
              s.textAlign = "left";
              s.verticalAlign = "baseline";
            },
          }),
        ],
        children_: [
          e(
            "thead",
            {},
            { children_: [e("tr", {}, { children_: args.headers.map((h) => e("th", { textContent: h })) })] },
          ),
          e(
            "tbody",
            {},
            {
              children_: args.rows.map((r) =>
                e("tr", {}, { children_: r.map((c) => e("td", {}, { children_: [c] })) }),
              ),
            },
          ),
        ],
      },
    ),
  });
  // Every list of concepts on a page (filled in by, built from, used in, part of, applied by): one
  // row each, its title, where it sits in the law, and an optional pill.
  presentation.contLinkList = (args) => ({
    root: e(
      "ul",
      {},
      {
        styles_: [
          ss(uniq("link_list"), {
            "": (s) => {
              s.listStyle = "none";
              s.padding = "0";
              s.margin = "0";
              s.display = "flex";
              s.flexDirection = "column";
              s.gap = pXS;
            },
          }),
        ],
        children_: args.hrefs.map((h, i) =>
          e(
            "li",
            {},
            {
              children_: [
                e("a", { href: h, textContent: args.texts[i] }),
                args.notes[i] ? e("span", { textContent: ` — ${args.notes[i]}` }, { styles_: [classMuted] }) : null,
                args.pillTexts[i] ? " " : null,
                !args.pillTexts[i]
                  ? null
                  : args.pillHrefs[i]
                    ? presentation.leafPillLink({ text: args.pillTexts[i], href: args.pillHrefs[i] }).root
                    : presentation.leafPill({ text: args.pillTexts[i] }).root,
              ],
            },
          ),
        ),
      },
    ),
  });

  // A group that can be folded away: open unless it is long.
  presentation.contDetails = (args) => ({
    root: e(
      "details",
      { open: args.open },
      {
        styles_: [
          ss(uniq("details"), {
            " > summary": (s) => {
              s.cursor = "pointer";
            },
            " > ul": (s) => {
              s.marginTop = pXS;
            },
          }),
        ],
        children_: [e("summary", { textContent: args.summary }), args.body],
      },
    ),
  });

  // ---- statute --------------------------------------------------------------

  // A statement quoted where it is used: its citation (a link to it), its text, and how it bears on the page.
  presentation.leafQuote = (args) => ({
    root: e(
      "blockquote",
      {},
      {
        styles_: [
          ss(uniq("quote"), {
            "": (s) => {
              s.margin = `${pS} 0`;
              s.paddingLeft = pM;
              s.borderLeft = `2px solid ${varCLine}`;
            },
            " > .cite": (s) => {
              s.display = "flex";
              s.gap = pS;
              s.alignItems = "baseline";
              s.flexWrap = "wrap";
              s.fontSize = ".85rem";
            },
          }),
        ],
        children_: [
          e("div", { className: "cite" }, { children_: [args.cite, args.note] }),
          args.text ? e("div", { textContent: args.text }) : null,
        ],
      },
    ),
  });

  presentation.contTocRoot = (args) => ({
    root: e(
      "ul",
      {},
      {
        styles_: [
          ss(uniq("toc"), {
            "": (s) => {
              s.listStyle = "none";
              s.paddingLeft = "0";
            },
            " ul": (s) => {
              s.listStyle = "none";
              s.paddingLeft = pL;
            },
          }),
        ],
        children_: args.children,
      },
    ),
  });
  presentation.contTocNode = (args) => ({
    root: e(
      "li",
      {},
      {
        children_: [
          args.container
            ? e(
                "span",
                {},
                {
                  styles_: [
                    ss(uniq("toc_container"), {
                      "": (s) => {
                        s.fontWeight = "600";
                      },
                    }),
                  ],
                  children_: [args.label],
                },
              )
            : args.label,
          // The terms scoped to this part of the law, indented under its heading like its children.
          args.terms
            ? e(
                "div",
                {},
                {
                  styles_: [
                    ss(uniq("toc_terms"), {
                      "": (s) => {
                        s.paddingLeft = pL;
                      },
                    }),
                  ],
                  children_: [args.terms],
                },
              )
            : null,
          args.children.length ? e("ul", {}, { children_: args.children }) : null,
        ],
      },
    ),
  });
  const classElem = ss(uniq("elem"), {
    "": (s) => {
      s.margin = `${pS} 0`;
      s.paddingLeft = pM;
      s.borderLeft = `2px solid ${varCLine}`;
    },
  });
  // The statement the URL names: tinted, so it stands out where the page scrolled to.
  const varCSelected = vs(uniq("c_selected"), "#e8f0fe", "#1f2a3d");
  // Only the statement's own line is tinted, not the items under it.
  const classSelected = ss(uniq("elem_selected"), {
    " > div:first-child": (s) => {
      s.background = varCSelected;
    },
  });
  presentation.classSelected = () => ({ value: classSelected });
  presentation.contStatuteElement = (args) => {
    const head = e(
      "div",
      {},
      {
        styles_: [
          ss(uniq("elem_head"), {
            "": (s) => {
              s.display = "flex";
              s.gap = pS;
              s.alignItems = "baseline";
              s.flexWrap = "wrap";
            },
          }),
        ],
        children_: [
          args.button,
          args.title
            ? e(
                args.titleHref ? "a" : "span",
                { textContent: args.title, href: args.titleHref },
                {
                  styles_: [
                    ss(uniq("elem_title"), {
                      "": (s) => {
                        s.fontWeight = "600";
                        s.whiteSpace = "nowrap";
                        s.color = "inherit";
                        s.textDecoration = "none";
                      },
                      ":hover": (s) => {
                        s.color = varCAccent;
                      },
                    }),
                  ],
                },
              )
            : null,
          args.text
            ? e(
                "span",
                {},
                {
                  styles_: [
                    ss(uniq("elem_text"), {
                      "": (s) => {
                        s.flex = "1 1 20rem";
                      },
                    }),
                  ],
                  children_: [args.text],
                },
              )
            : null,
          args.pills.length
            ? e(
                "span",
                {},
                {
                  styles_: [
                    ss(uniq("elem_pills"), {
                      "": (s) => {
                        s.display = "inline-flex";
                        s.flexWrap = "wrap";
                        s.gap = pXS;
                      },
                    }),
                  ],
                  children_: args.pills,
                },
              )
            : null,
          args.anchor,
        ],
      },
    );
    const root = e(
      "div",
      { id: args.id },
      {
        styles_: [classElem, ...(args.selected ? [classSelected] : [])],
        children_: [head, args.panel, ...args.children],
      },
    );
    if (statusColor[args.status] && args.status !== "none") root.style.borderLeftColor = statusColor[args.status];
    return { root };
  };
  presentation.contLeanPanel = () => ({
    root: e(
      "div",
      {},
      {
        styles_: [
          ss(uniq("lean_panel"), {
            "": (s) => {
              s.margin = `${pS} 0 ${pM} 0`;
            },
          }),
          classHidden,
        ],
      },
    ),
  });
  presentation.contDeclCard = (args) => ({
    root: e(
      "div",
      {},
      {
        styles_: [
          ss(uniq("decl_card"), {
            "": (s) => {
              s.marginBottom = pM;
            },
            " pre": (s) => {
              s.marginTop = pXS;
            },
          }),
        ],
        children_: [
          e(
            "div",
            {},
            {
              styles_: [
                ss(uniq("decl_head"), {
                  "": (s) => {
                    s.fontSize = ".9rem";
                    s.display = "flex";
                    s.gap = pS;
                    s.alignItems = "baseline";
                    s.flexWrap = "wrap";
                  },
                }),
              ],
              children_: args.header,
            },
          ),
          args.body,
        ],
      },
    ),
  });

  // ---- forms ------------------------------------------------------------------

  const classNeeded = ss(uniq("needed"), {
    "": (s) => {
      s.background = varCNeeded;
    },
  });
  const classHidden = ss(uniq("hidden"), {
    "": (s) => {
      s.display = "none";
    },
  });
  presentation.classNeeded = () => ({ value: classNeeded });
  presentation.classHidden = () => ({ value: classHidden });
  presentation.contFormField = (args) => ({
    root: e(
      "div",
      { "data-path": args.path },
      {
        styles_: [
          ss(uniq("field"), {
            "": (s) => {
              s.margin = `${pS} 0`;
              s.padding = `${pXS} ${pS}`;
              s.borderRadius = radius;
            },
            " > label": (s) => {
              s.display = "block";
            },
          }),
        ],
        children_: [
          e(
            "label",
            {},
            {
              children_: [
                document.createTextNode(args.name),
                args.doc
                  ? e(
                      "span",
                      { textContent: args.doc },
                      {
                        styles_: [
                          classMuted,
                          ss(uniq("field_doc"), {
                            "": (s) => {
                              s.display = "block";
                              s.fontSize = ".85rem";
                            },
                          }),
                        ],
                      },
                    )
                  : null,
              ],
            },
          ),
          ...args.terms,
          args.source
            ? e(
                "div",
                {},
                {
                  styles_: [
                    classMuted,
                    ss(uniq("field_source"), {
                      "": (s) => {
                        s.fontSize = ".8rem";
                      },
                    }),
                  ],
                  children_: [args.source],
                },
              )
            : null,
          args.control,
        ],
      },
    ),
  });
  const classControl = ss(uniq("control"), {
    "": (s) => {
      s.marginTop = pXS;
      s.padding = `${pXS} ${pS}`;
      s.border = `1px solid ${varCLine}`;
      s.borderRadius = radius;
      s.background = varCBg;
      s.color = varCFg;
    },
  });
  presentation.inputSelect = (args) => ({
    root: e(
      "select",
      {},
      {
        styles_: [classControl],
        children_: [
          ...(args.unknownLabel !== undefined ? [e("option", { value: "", textContent: args.unknownLabel })] : []),
          ...args.values.map((val, i) => e("option", { value: val, textContent: args.labels[i] })),
        ],
      },
    ),
  });
  presentation.inputText = (args) => ({
    root: e(
      "input",
      {
        type: args.kind,
        placeholder: args.placeholder,
        value: args.value ?? "",
        size: args.size || undefined,
        min: args.kind === "number" ? "0" : undefined,
        step: args.kind === "number" ? "1" : undefined,
      },
      { styles_: [classControl] },
    ),
  });
  presentation.inputTextArea = (args) => ({
    root: e(
      "textarea",
      { placeholder: args.placeholder, rows: args.rows },
      {
        styles_: [
          classControl,
          ss(uniq("textarea"), {
            "": (s) => {
              s.width = "100%";
              s.maxWidth = "48rem";
              s.boxSizing = "border-box";
            },
          }),
        ],
      },
    ),
  });
  presentation.contFieldset = (args) => ({
    root: e(
      "fieldset",
      { "data-path": args.path },
      {
        styles_: [
          ss(uniq("fieldset"), {
            "": (s) => {
              s.border = `1px solid ${varCLine}`;
              s.borderRadius = radius;
              s.margin = `${pS} 0`;
              s.padding = `${pS} ${pM}`;
            },
            " > legend": (s) => {
              s.fontWeight = "600";
            },
          }),
        ],
        children_: [
          e(
            "legend",
            {},
            {
              children_: [
                document.createTextNode(`${args.legend} `),
                args.tag ? e("span", { textContent: args.tag }, { styles_: [classMuted] }) : null,
              ],
            },
          ),
          args.doc
            ? e(
                "div",
                { textContent: args.doc },
                {
                  styles_: [
                    classMuted,
                    ss(uniq("fieldset_doc"), {
                      "": (s) => {
                        s.fontSize = ".85rem";
                      },
                    }),
                  ],
                },
              )
            : null,
          ...args.children,
        ],
      },
    ),
  });
  presentation.contListEditor = (args) => {
    const items = e(
      "div",
      {},
      {
        styles_: [
          ss(uniq("list_items"), {
            "": (s) => {
              s.marginLeft = pL;
            },
          }),
        ],
      },
    );
    const add = presentation.inputButton({ text: `+ ${args.addLabel}`, primary: false }).root;
    return { root: e("div", {}, { children_: [items, add] }), items, add };
  };
  presentation.contListRow = (args) => {
    const remove = presentation.inputButton({ text: `− ${args.removeLabel}`, primary: false }).root;
    return {
      root: e(
        "div",
        {},
        {
          styles_: [
            ss(uniq("list_row"), {
              "": (s) => {
                s.display = "flex";
                s.gap = pS;
                s.alignItems = "flex-start";
                s.margin = `${pS} 0`;
              },
            }),
          ],
          children_: [remove, args.body],
        },
      ),
      remove,
    };
  };
  presentation.leafResultBox = (args) => ({
    root: e(
      "div",
      {},
      {
        styles_: [
          ss(uniq("result"), {
            "": (s) => {
              s.padding = pM;
              s.borderRadius = radius;
              s.margin = `${pM} 0`;
              s.border = `1px solid ${varCLine}`;
            },
          }),
          args.state === "true"
            ? ss(uniq("result_true"), {
                "": (s) => {
                  s.background = varCTrue;
                },
              })
            : args.state === "false"
              ? ss(uniq("result_false"), {
                  "": (s) => {
                    s.background = varCFalse;
                  },
                })
              : args.state === "unknown"
                ? ss(uniq("result_unknown"), {
                    "": (s) => {
                      s.background = varCNeeded;
                    },
                  })
                : ss(uniq("result_value"), {
                    "": (s) => {
                      s.background = varCSurface;
                    },
                  }),
        ],
        children_: [
          e("h3", { textContent: args.title }),
          ...args.lines.map((l) =>
            e(
              "p",
              {},
              {
                styles_: [
                  classMuted,
                  ss(uniq("result_line"), {
                    "": (s) => {
                      s.margin = `${pXS} 0`;
                    },
                  }),
                ],
                children_: [l],
              },
            ),
          ),
        ],
      },
    ),
  });

  // ---- chat -----------------------------------------------------------------------

  presentation.leafLabelled = (args) => ({
    root: e(
      "label",
      {},
      {
        styles_: [
          ss(uniq("labelled"), {
            "": (s) => {
              s.display = "inline-flex";
              s.gap = pS;
              s.alignItems = "baseline";
              s.marginRight = pL;
            },
          }),
        ],
        children_: [document.createTextNode(args.label), args.control],
      },
    ),
  });
  presentation.contChat = (args) => ({
    root: e(
      "div",
      {},
      {
        children_: [
          e("p", {}, { children_: args.controls }),
          args.log,
          e(
            "p",
            {},
            {
              styles_: [
                ss(uniq("chat_send_row"), {
                  "": (s) => {
                    s.display = "flex";
                    s.gap = pS;
                    s.alignItems = "flex-start";
                    s.flexWrap = "wrap";
                  },
                }),
              ],
              children_: [args.input, args.send, args.status],
            },
          ),
        ],
      },
    ),
  });
  // The chat log is a contStack the app appends messages to; this class makes it scroll.
  const classChatLog = ss(uniq("chat_log"), {
    "": (s) => {
      s.border = `1px solid ${varCLine}`;
      s.borderRadius = radius;
      s.padding = pS;
      s.minHeight = "8rem";
      s.maxHeight = "60vh";
      s.overflowY = "auto";
    },
  });
  presentation.classChatLog = () => ({ value: classChatLog });
  presentation.leafChatMessage = (args) => ({
    root: e(
      "div",
      {},
      {
        styles_: [
          ss(uniq("msg"), {
            "": (s) => {
              s.margin = `${pS} 0`;
            },
            " .body": (s) => {
              s.whiteSpace = "pre-wrap";
            },
          }),
          args.role === "user"
            ? ss(uniq("msg_user"), {
                " .body": (s) => {
                  s.color = varCAccent;
                },
              })
            : ss(uniq("msg_assistant"), {}),
        ],
        children_: [
          e("span", { textContent: args.who }, { styles_: [classMuted] }),
          Object.assign(args.body, { className: `${args.body.className} body` }),
        ],
      },
    ),
  });
  presentation.leafChatToolNote = (args) => ({
    root: e(
      "div",
      { textContent: args.text },
      {
        styles_: [
          classMuted,
          ss(uniq("tool_note"), {
            "": (s) => {
              s.fontSize = ".8rem";
              s.marginLeft = pL;
            },
          }),
        ],
      },
    ),
  });

  /** @type {any} */ (window).horeiPresentation = presentation;
}
