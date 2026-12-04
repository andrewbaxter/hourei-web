# 法令 in Lean

Japanese law encoded in Lean 4, one provision at a time, with every definition
tied to the exact element of the official e-Gov text it implements. The Lean
environment is the single source of truth; the explorer, forms, translations and
progress reports are all derived from it by export.

Status: library and first encoding (Banking Act, Chapter 7-6 registration rules).
Explorer, MCP server and agent pipeline are not started yet.

## Layout

```
lean/                 Lake project
  Horei/              the library (English identifiers)
    Source.lean       SourceKind, Instrument, Provision, Term
    Attr.lean         `instrument` command, @[provision], @[term]
    Rule.lean         unless' / anyOf / allOf — labelled rule shapes
    Date.lean         Date and statutory period predicates
    Check.lean        citation-required linter, #check_axioms
    Export.lean       #export_corpus → JSON for downstream tools
  Law/                encodings, one Lake module per article group
    L356AC0000000059/ 銀行法 (e-Gov law ID)
  Tests/              concrete cases decided by `decide`, general theorems, checks
snapshots/<lawId>/    pinned e-Gov XML the encodings were written against
tools/coverage.py     which snapshot elements the corpus cites, and which it does not
flake.nix             dev shell with the pinned Lean toolchain
```

## Conventions

**Names.** Everything the library provides is English (`Date`, `provision`,
`#check_axioms`). Everything that comes from a statute is Japanese, written as
«guillemet-quoted» identifiers because Lean only accepts ASCII and Greek-like
letters in bare identifiers: `«登録申請者»`, `«第一号該当»`. Attribute keywords
cannot be Japanese at all (Lean parses them as identifier-like symbols), so the
split is a rule, not a preference.

**Citations.** Every `def`, `theorem`, `structure` and `inductive` in a `Law`
module carries `@[provision "52_61_5/1/1/3"]`: article, paragraph, item and
subitems as e-Gov `Num` values. The linter rejects uncited declarations. The
instrument is named once per file:

```lean
instrument "356AC0000000059" "356AC0000000059_20260812_508AC0000000064" "法律" "銀行法"
```

**Terms.** `@[term "電子決済等代行業" en "electronic payment intermediary services"]`
records the source term and translations. `status "open"` marks open-textured
terms (「適切」), `status "delegated"` marks terms another instrument defines
(「内閣府令で定める」). Both are exposed as inputs until that other source is
encoded; when it is, its reading is a separately cited definition that refines
the leaf. Nothing is ever edited to absorb another authority's interpretation.

**Source tiers.** `SourceKind` distinguishes statute, cabinet orders,
ordinances, public notices, local ordinances, administrative guidance and case
law. Administrative guidance (FSA Supervisory Guidelines and the like) is not
law: it records how one authority reads a term when it is the one applying it,
and is encoded as that authority's qualified reading, never merged into the
statute tier.

**Rules are decidable.** Every predicate has a `Decidable` instance so concrete
cases run with `decide`, forms can be evaluated, and general properties can
still be proven as theorems.

**Procedural duties** of authorities (notify within N days, keep a register) are
not encoded yet; the coverage report lists them as unencoded rather than hiding
them.

## Build

```sh
nix develop           # or install Lean 4.35.0 via elan
cd lean && lake build # builds library, encodings, runs tests and checks, writes .lake/build/corpus.json
python3 -I ../tools/coverage.py ../snapshots/356AC0000000059/*.xml .lake/build/corpus.json --article 52_61
```

Fetching a snapshot:

```sh
curl 'https://laws.e-gov.go.jp/api/2/law_data/<law_revision_id>?response_format=xml' -o snapshots/<lawId>/<law_revision_id>.xml
```

## License

0BSD. Statute text is not subject to copyright (著作権法 第十三条).
