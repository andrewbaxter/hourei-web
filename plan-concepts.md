# Explorer: statements, concepts and forms

How the explorer presents the law and its Lean encoding. Covers both
repositories: the export changes in hourei (`laws/`), the UI in hourei-web.

## Terms

- **Statement**: an element of the statute tree from the e-Gov XML (article,
  paragraph, item, subitem, 別表 and its rows), identified by its citation path
  (`52_61_5/1/1/3`).
- **Concept**: what the UI shows for a cited Lean declaration: a defined
  term, a rule, a structure. The UI, URLs, breadcrumbs and labels say
  "concept"; the export and Lean keep "declaration" (`DeclExport`,
  `@[provision]`), since a concept is presented from one declaration.
  A concept's title is its term when it has one (`@[term]`), otherwise its
  Lean name.
- **Form**: the calculator for a concept whose IR is a function.

## Principles

- **Coverage belongs to statements, not concepts.** A statement is
  cited / covered / partial / none. A concept has no coverage: its definition
  is whatever has been encoded so far, and more law may refine it.
- **No provision is a concept's home.** A concept is defined by several
  provisions equally (公職選挙法 第九条 gives the conditions, 第十一条 the
  disqualifications; a 政令 fills in what the Act delegates). The
  declaration's own `@[provision]` is an encoding choice and gets no special
  treatment in the UI.
- **First hops only.** Concept pages and the tree show direct edges. Only the
  form (the interpreter) follows the definition transitively.
- **No graph picture.** The links are the graph. The one-hop star
  (`leafDepGraph`) duplicates the edge lists and is removed.
- **Every page and statement has a URL**, and every link keeps the selected
  view (`at`/`bills`), since edges can differ per view.

## Data

From the export (exists):

- `provision`: declaration → statement.
- `deps`: declaration → declarations it uses directly (type and body); "used
  by" is its inverse.
- `applies`: 準用, declaration → applied provision, with its 読み替え.
- `term`: source term, translations, status (defined / delegated / open /
  external).
- `vectors`: recorded cases for a function.

**Statements a concept is part of** (derived, no new data): the statement the
concept cites, and the statements cited by its first-hop dependencies that
have no term of their own. A dependency with a term is a separate concept
(an out-edge), so «日本国民» does not mark every statement of 国籍法 as part
of every concept that uses it.

### Export changes (hourei)

1. **`DEFINES` as an exported edge.** When a 政令 or 府令 fills in a term the
   Act delegates and an import cycle prevents the Act from calling it, the
   link is today a `-- DEFINES «…»` / `-- DEFINES-PART` comment read only by
   horei-lint, so the UI cannot see it. Replace it with an attribute
   (`@[defines «銀行法».«X»]`, part or whole) exported on the declaration, and
   emit the same edge when the Act's declaration calls the filling one
   directly, so both wirings look the same downstream.
2. **Typed edges.** `defines` carries a role: fill-in (delegation), reading
   (an authority's reading, e.g. FSA guidance; not law). The role follows
   from the supplying instrument's kind (guidance and case law read), so the
   attribute does not state it. Ordinary `deps` stay "uses"; `applies` stays
   準用.
3. **Scope of a term.** The scope the statute states
   (「この法律において」「この章において」「この条において」) is read by the
   explorer from the cited element's text, which it has; nothing is added to
   the export for it.
4. **Cross-references.** `horei-site generate` records on each element the
   references horei-lint's parser finds in its text (`links`: character
   range, target law and path), for the in-text links.

Neither the new `defines` field nor `links` is something an older reader
cannot handle (it ignores them), so `IR_VERSION` and `SITE_VERSION` stay as
they are.

5. **Page data, generated.** `horei-site generate` writes what each
   explorer page shows, so a page reads one file (or one card page) and
   nothing else (`horei_search::page` has the formats):
   - `page/law/<law>.json`: the contents outline and the glossary of terms
     scoped above article level, grouped by scope;
   - `page/law/<law>/<article>.json`: the article's elements with their
     text links already resolved (cross-references, delegating phrases,
     defined terms), their pills, the glossary of terms scoped to the
     article, its breadcrumb and its range in the search index;
   - `page/edges/<law>/<path>.json`: the full part-of and applied-by lists
     of a statement whose pills show only the first three;
   - `page/cards/`: one card per concept, paged by name like `decls/`: its
     place, the statements it is part of (quoted), and every edge list.
   Every concept named in these is a reference carrying its term and its
   **place**: the scope it is listed under (its breadcrumb), computed once
   by `horei_search::scope`. A concept is part of several statements, so
   lists group and cite concepts by place, never by the declaration's own
   `@[provision]`.

   `law/<law>.json` stays the whole law for the MCP server and the
   in-browser AI tools; `decls/` stays the interpreter's (records carry
   `vectors` in addition). All of it is additive, so the declarations
   format stays at 1.

## Pages and URLs

| Page | URL | Breadcrumb |
|---|---|---|
| Laws | `#/` | Laws |
| Law tree | `#/law/<lawId>` | Laws › 銀行法 |
| Statement | `#/law/<lawId>/<path>` (the article page, scrolled to and highlighting the statement) | Laws › 銀行法 › 第五十二条の六十一の五 |
| Concept | `#/concept/<name>` | its scope (below) › concept |
| Form | `#/form/<name>?<inputs>` | … › concept › Form |

- `#/decl/<name>` redirects to `#/concept/<name>`.
- **Concept scope** (breadcrumb and glossary placement): the stated scope
  if any; otherwise the lowest common ancestor of the statements the concept
  is part of, within one law; otherwise the law of its declaration.
  Library helpers (`Horei.*`) go under a `Library` root; uncited helpers
  under their module's article.
- **Form inputs in the URL**, so a filled-in calculation can be linked,
  reloaded and gone back to. The breadcrumb leads back to the concept.

## Law tree: one axis per kind of information

| Information | Axis |
|---|---|
| Coverage | left gutter marker, a Material Symbols icon named in `site/icons.json` (the font is subset to those): colour and shape (not colour alone), and a muted empty circle when uncovered |
| Lean encoding | the same gutter marker is the button; it opens a panel under the statement listing the concepts that cite it, with their Lean source |
| Cross-references, delegating phrases (「政令で定める」) | in the text, solid underline, to the target statement |
| Defined-term uses (later) | in the text, dotted underline, to the concept |
| Permalink / select | the element's own number (第一条, ２, 一); a hover ¶ for paragraphs that show none. Each is a plain link to the statement's URL; the router sees the article is already shown and only moves the highlight, without re-rendering |
| Selected statement | background tint over the element |
| Search hits | `<mark>` on the matched span |
| Part of, filled by / defines, applied by (準用), examples | small pills at the end of the element, each a link: "part of «選挙権を有する»", "filled by 施行令5", "open input" (delegated, not yet encoded), "defines 銀行法15①" |
| Bill changes in a view | inserted and struck-through text |

Gutter: about the Lean side. Text: links between parts of the statute.
Number: where the statement is. Background: what is selected. Pills: how
the statement is used elsewhere.

**Per-scope glossary.** A law, chapter or article page lists the concepts
scoped to it, with a term only (rules would flood it): term, translations,
status. Delegated and open-textured terms stand out: they are the form's
inputs until something fills them.

## Concept page

1. Title (term, translations, status), kind, instrument type pill (Act /
   Cabinet Order / Ordinance / Guidance; guidance marked as a reading, not
   law), docstring.
2. **Defined by**: the statements the concept is part of, as equals, each
   with its text quoted and a link to its anchor.
3. **Filled in by** / **Defines** / **Applies** (with the 読み替え) /
   **Reading by**: typed edges, each with its instrument pill. A delegated
   term with nothing filling it says it is asked for as an input.
4. **Uses**: first-hop dependencies that are concepts.
5. **Used by**: first-hop users. Grouped by law and article with counts,
   collapsed when long (basic types will have hundreds).
6. **Examples**: the vectors, each opening the form prefilled.
7. Lean source (identifiers linked to concepts); "Open form" when the IR is
   a function; the IR error otherwise.

## Search

The `search` branch already finds concepts by name, term and translations
and scopes results to the page; results link to `#/concept/…`.

## Work list

hourei:
- [x] `@[defines]` attribute (`defines «A», part «B»`), exported with its
      role; horei-lint reads it from the export; the worker brief
      (tx/WORKER.md) says to write it; the 457 `DEFINES` comments converted.
- [x] The same edge emitted for directly wired fill-ins (a declaration of a
      superior instrument calling one of a subordinate instrument; whole when
      it is the caller's only such call, in part otherwise).
- [x] Term scope: read in the explorer instead (above).
- [x] horei-api mirror (`Definition`, `DefinitionRole`); no version bump
      (above). Element `links` from horei-lint's reference parser.
- [x] `Interpreter::inputs_of`: a vector's arguments as form inputs.

hourei-web:
- [x] Rename decl → concept in routes, hrefs, labels; redirect `#/decl/`.
- [x] Concept page as above; `leafDepGraph` and `contMetaGrid` removed.
- [x] Breadcrumbs: concept under its scope, form under its concept; law
      breadcrumbs down to the article.
- [x] Form inputs in the URL (`in=`, JSON); examples prefill.
- [x] Statement anchors: highlight on load; the § anchor selects without
      re-routing (the element number itself is not a link yet).
- [x] Tree axes: in-text cross-reference links, pills (each kind capped at
      three, then a count). The existing Lean button and coloured left border
      remain the gutter marker.
- [x] "+N" on the part-of and applied-by pills links to the statement's
      edges page (`#/edges/<law>/<path>`): every concept it is part of and
      every provision applying it, grouped by law and article like "Used
      by".
- [x] Per-scope glossary on law and article pages. Chapters have no page:
      the law page groups its glossary by chapter.
- [x] `search` (merged before this); results link to concepts.
