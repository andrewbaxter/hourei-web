# 法令 in Lean

Japanese law encoded in Lean 4, one provision at a time, with every definition
tied to the exact element of the official e-Gov text it implements. The Lean
environment is the single source of truth; the explorer, forms, translations and
progress reports are all derived from it by export.

Status: library, first encoding (Banking Act, Chapter 7-6 registration rules),
IR export, Rust interpreter checked against Lean, static explorer with forms,
MCP server (stdio and HTTP), bring-your-own-key assistant in the explorer,
agent runner with a compile-and-feed-back loop (tested with canned answers; not
yet run against the API).

## Layout

```
lean/                 Lake project
  Horei/              the library (English identifiers)
    Source.lean       SourceKind, Instrument, Provision, Term
    Attr.lean         `instrument` command, @[provision], @[term]
    Rule.lean         unless' / anyOf / allOf — labelled rule shapes
    Date.lean         Date and statutory period predicates
    IR.lean           the first-order IR and the compiler from elaborated terms
    Vectors.lean      `#vector` — concrete cases recorded for differential tests
    Check.lean        linters (citation, IR), #check_axioms, #check_decidable
    Export.lean       #export_corpus → corpus.json
  Law/                encodings, one Lake module per article group
    L356AC0000000059/ 銀行法 (e-Gov law ID)
  Tests/              cases decided by `decide`, theorems, vectors, checks, export
crates/
  api/                serde mirror of the export: the contract with everything downstream
  eval/               IR interpreter (partial inputs → needed inputs), forms, vector check
  cli/                `horei`: check-vectors, list, form, eval, site
  explorer/           the explorer application (wasm): pages in Rust, calling presentation components
                      build.rs describes every component once → Rust glue + site/style_export.d.ts
  server/             `horei-server`: MCP over stdio or HTTP (htwrap), static host for the site
  agents/             `horei-agents`: encoding agents — prompt, build, feed back, record
  deploy/             `horei-deploy`: the Cloud Run deployment as an adastra graph (Google provider via exterra)
agents/               GUIDE.md (the agents' instructions); state.json and transcripts/ are generated
deploy/               state.sanitized.json (committed by CI after each production apply); providers/ is generated
site/                 presentation layer: style.js (components + CSS-in-JS), style_test.js + index_test.html
                      (mock pages), ai.js (SDK loop), style_export.d.ts (generated contract); data/, pkg/ generated
snapshots/<lawId>/    pinned e-Gov XML the encodings were written against
nix/providers.nix     the Terraform provider pinned by version and checksum
flake.nix             Lean toolchain, crane builds (native, wasm, deploy staged separately), checks, site, image
```

## How it fits together

1. **Lean** holds the law. `@[provision "52_61_5/1/1/3"]` ties each declaration
   to an e-Gov element; `@[term …]` records the source term, translations and
   whether it is open-textured or delegated. Concrete cases are `example … := by
   decide`; general properties are theorems.
2. **IR.** `Horei.IR.compileDecl` lowers each cited definition to a small
   first-order language (connectives, equality and order, `∃ x ∈ list`,
   structure fields, enumerations, options, dates, calls). What does not fit is
   exported with an `irError` and flagged by the `linter.irRequired` linter.
3. **Vectors.** `#vector «登録を拒否されない» «基準日» «清廉な法人»` records the
   rule, its arguments as literal IR, and the truth value Lean computes.
4. **Export.** `#export_corpus` writes `corpus.json`: instruments, declarations
   (citation, term, type, docstring, source lines, dependencies, IR), vectors.
5. **Rust.** `horei-eval` interprets the IR. Inputs may be unknown; connectives
   short-circuit around unknowns and the result lists exactly the inputs that
   still matter, which is what the forms ask for next. `horei check-vectors`
   (and `cargo test`, and `nix flake check`) fail if the interpreter disagrees
   with Lean on any vector.
6. **Explorer.** `horei site` turns snapshots plus the export into JSON; the
   static page shows each law with coverage status per element, a Lean button
   per element (or "not yet encoded"), term links from statute text to
   definitions, declaration pages with source, dependency graph and a form that
   evaluates the rule in the browser. UI follows the browser locale (English or
   Japanese) and falls back to Japanese. The split follows sunwet: the
   application is Rust compiled to wasm (`crates/explorer`), the components
   are JavaScript with their CSS attached (`site/style.js`), the contract
   between them is a `Func` list in `crates/explorer/build.rs` that generates
   both the Rust call glue and `site/style_export.d.ts`, and
   `site/index_test.html#<page>` renders every page from mock data for
   reviewing style without data, wasm or a server. `tsc -p site` checks the
   components against the declaration; a Rust test fails when the committed
   declaration is stale.

7. **MCP.** `horei-server` exposes the corpus to AI assistants: `list_laws`,
   `list_rules`, `search` (statute text and declarations), `get_provision`,
   `get_declaration`, `get_form`, `evaluate`, plus each law as a resource. It
   reads the directory `horei site` writes, so hosted and local servers see
   exactly what the explorer shows. `mcp-stdio` is for local clients; `serve`
   answers MCP at `/mcp` (streamable HTTP, stateless) and serves the explorer
   from `--static`. The explorer's "AI integration" page carries VS Code and
   Cursor install links, the Claude Code command and a config snippet for the
   hosted URL. No database yet: the corpus fits in memory, and search is a
   scan; `good-ormning` comes in when there is state to keep.

8. **Browser assistant.** The explorer's "AI assistant" page takes an Anthropic
   API key (kept in `sessionStorage`, gone when the tab closes) and runs a
   streaming tool-use loop in the page with the same seven tools as the MCP
   server, implemented in JavaScript over the loaded data and the wasm
   interpreter. Requests go straight from the browser to the API with the
   user's key; nothing passes through the site's host. The SDK is loaded from
   esm.sh at a pinned version only when that page is opened, so the rest of the
   site has no third-party runtime dependency.

9. **Agents.** `horei-agents plan <lawId>` lists articles with unencoded
   elements. `horei-agents run <lawId> <article>` sends the guide, the law's
   existing vocabulary and the article text (every element prefixed with its
   citation path) to a model, writes the two files it returns into the Lake
   project, runs `lake build`, and sends compiler errors and linter warnings
   back until the build is clean; then the exported vectors are run through the
   interpreter and any new declaration without IR is sent back too. A final
   pass asks the model to translate the Lean back into Japanese prose and list
   where it is narrower or broader than the statute, saved with the transcript
   for the human reviewer. Failed attempts are rolled out of the tree. There is
   no official Rust SDK, so the Messages API is called over plain HTTP.
   `--fake-response FILE` exercises the loop without a key; `queue <lawId>`
   works through every article with unencoded elements, largest first.
   Cost: the guide and the law's vocabulary go as cached system blocks;
   `--model` is a ladder (default `claude-haiku-5-5,claude-sonnet-5-5,claude-opus-5-5`)
   and a stronger model takes over the same conversation only after the cheaper
   one has spent its `--attempts`; `--review-model` picks who writes the
   back-translation review (default: top of the ladder). `--workers N` runs N
   articles at once, each in its own copy of the Lake tree under `agents/work/`,
   and integrates each success into the main tree one at a time, rebuilding
   there so two workers cannot land clashing names. Token use is recorded per
   task and summed by `status`.

10. **Deployment** (`crates/deploy`). The explorer and the MCP endpoint are one
    Cloud Run service running `horei-server` from the image `nix build .#image`
    produces (`horei-server --static site` plus `/mcp`). The infrastructure is
    an [adastra](https://github.com/andrewbaxter/adastra) graph: the Cloud Run,
    Artifact Registry and IAM APIs, a Docker repository, the pushed image, a
    runtime service account with no roles (`<name>-run`), and the service
    (public through `invoker_iam_disabled`, which needs no `allUsers`
    binding and so survives domain-restricted sharing). Google resources come from the
    Terraform provider through exterra; `nix/providers.nix` pins the provider
    by version and checksum and the deploy crate's `build.rs` reads its schema
    to generate typed node builders, so the provider is fetched once and cached
    like any other store path (in CI the whole nix store is cached between
    runs). The pushed image is a custom resource: the archive's store hash is
    the tag, `skopeo` pushes it and reads back the digest, and the service runs
    the digest, so a rebuilt image replaces the pushed image and updates the
    service in one apply. Replaced images stay in the registry (earlier
    revisions still name them, for rollback; Artifact Registry also refuses to
    delete tagged manifests); the repository's cleanup policy keeps the newest
    ten and prunes older ones a day after upload, and destroying the repository
    removes the rest. State is kept in a GCS bucket through adastra's GCS store
    (generation-conditional writes and a lock object).
    After `apply`, `destroy` and `refresh` the program writes a *sanitized*
    state, every sensitive value replaced by a salted hash, next to the state
    in the bucket and to `deploy/state.sanitized.json`; CI commits that file,
    and pull requests run `diff --against deploy/state.sanitized.json` and post
    the result as a comment (and in the job summary), with no access to the
    real state. There are no keys: CI authenticates with GitHub's OIDC token
    through workload identity federation (`google-github-actions/auth`) as
    `hourei-ci@hourei-513313`, which is Owner of the production project and an
    object user on `gs://global-513313-adastra-states/hourei/`, where the
    state lives (`hourei/state.json`, `.lock`, `.sanitized.json`). The pool,
    provider (accepting only this repository's ID), account and bucket are
    managed outside this repository; the workflow names them in its `env`, so
    CI needs no secrets or variables. The auth step yields a credentials file,
    which the state store (adastra reads `GOOGLE_APPLICATION_CREDENTIALS`,
    refreshing as needed) and the provider use, and an access token
    (`GOOGLE_OAUTH_ACCESS_TOKEN`) for pushing the image. Pull requests from
    forks get no OIDC token and skip the diff. With `--domain` (CI:
    `hourei.isandrew.com`, the apex of zone `hourei-isandrew-com` in
    `global-513313`, delegated from `isandrew.com`) the graph also proves
    ownership (a Site Verification token in a TXT record, then the verified
    web resource, which needs the `siteverification` OAuth scope), maps the
    domain to the service with a Cloud Run domain mapping (free, with a
    managed certificate), and points A/AAAA records at Google's front end,
    since a zone apex cannot hold a CNAME. Organization policy must allow
    the Cloud Run, Artifact Registry and IAM APIs in the project; Cloud Run
    pulls from Artifact Registry only.
    Costs are kept down without a CDN: the service scales to zero and is
    capped at `--max-instances` (default 3); `nix build .#site` puts every
    asset except `index.html` under `_/<content hash>/` and writes brotli and
    gzip copies next to each compressible file, and `horei-server` serves
    `_/` as `immutable` for a year, everything else with `no-cache` and an
    ETag (so `index.html` is a 304 until a deploy changes it), picking the
    precompressed copy from `Accept-Encoding`. A cold visit transfers about a
    tenth of the uncompressed size; a repeat visit, one revalidation.

## Conventions

**Names.** Everything the library provides is English (`Date`, `provision`,
`#check_axioms`). Everything that comes from a statute is Japanese, written as
«guillemet-quoted» identifiers because Lean only accepts ASCII and Greek-like
letters in bare identifiers: `«登録申請者»`, `«第一号該当»`. Attribute keywords
cannot be Japanese at all (Lean parses them as identifier-like symbols), so the
split is a rule, not a preference.

**Citations.** Every `def`, `theorem`, `structure` and `inductive` in a `Law`
module carries `@[provision "52_61_5/1/1/3"]`: article, paragraph, item and
subitems as e-Gov `Num` values. The linter rejects uncited declarations and
`horei site` rejects citations that match no element of the snapshot. The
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

**Rules are decidable and executable.** Every predicate has a `Decidable`
instance (`#check_decidable` enforces it) so concrete cases run with `decide`,
and every cited definition compiles to the IR so the same rule runs in the
browser. The two evaluators are kept honest by the vectors.

**Procedural duties** of authorities (notify within N days, keep a register) are
not encoded yet; the explorer shows them as not yet encoded rather than hiding
them.

## Build

```sh
nix develop                      # Lean 4.35, Rust with wasm target, wasm-bindgen
cd lean && lake build            # library, encodings, tests, checks, .lake/build/corpus.json
cd .. && cargo test              # interpreter vs Lean vectors (reads lean/.lake/build/corpus.json)
cargo run -p horei -- check-vectors
cargo run -p horei -- form '«銀行法».«登録拒否事由»'
cargo run -p horei -- site       # site/data from snapshots/ and the corpus
cargo build --release -p horei-explorer --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir site/pkg --out-name horei \
  "$(cargo metadata --format-version 1 | jq -r .target_directory)/wasm32-unknown-unknown/release/horei_explorer.wasm"
python3 -m http.server -d site   # open http://localhost:8000/ (and /index_test.html#atoms for the style pages)
tsc -p site                      # components vs the generated declaration
cargo run -p horei-server -- --data site/data serve --static site   # same, plus MCP at /mcp
cargo run -p horei-server -- --data site/data mcp-stdio             # for local MCP clients
cargo run -p horei-agents -- plan 356AC0000000059 --article 52_61    # what is left to encode
ANTHROPIC_API_KEY=… cargo run -p horei-agents -- run 356AC0000000059 52_61_7
```

Deploying (the dev shell sets `HOREI_PROVIDERS`; outside it, `nix build .#providers`
and point `HOREI_PROVIDERS` at the result, or symlink it to `deploy/providers`):

```sh
# No keys: the state store uses gcloud application default credentials (or
# GOOGLE_APPLICATION_CREDENTIALS); the provider and the image push use a token.
export GOOGLE_OAUTH_ACCESS_TOKEN=$(gcloud auth print-access-token)
export HOREI_GCP_PROJECT=P HOREI_STATE_BUCKET=B HOREI_STATE_KEY=prefix/state   # bucket must exist
nix build .#image .#horei-deploy -o out               # out = the image archive, out-1/bin/horei-deploy
out-1/bin/horei-deploy --image "$(readlink -f out)" diff
out-1/bin/horei-deploy --image "$(readlink -f out)" apply
out-1/bin/horei-deploy url
out-1/bin/horei-deploy --image "$(readlink -f out)" diff --against deploy/state.sanitized.json  # what CI does on PRs
out-1/bin/horei-deploy destroy
```

Testing without a registry or a bucket: `--image-ref us-docker.pkg.dev/cloudrun/container/hello`
runs a public image instead of pushing one, and `--state-file state.json` keeps
the state locally. `cargo test -p horei-deploy` covers the graph with mock
resources and the sanitized round trip; with `fake-gcs-server`, `registry`
(distribution) and `skopeo` on PATH (the dev shell) it also exercises the GCS
store and, given `HOREI_TEST_IMAGE=$(nix build .#image --print-out-paths)`,
pushes the real image into a throwaway local registry.

Or all at once: `nix build .#site` produces the deployable directory, and
`nix flake check` runs the Lean build, the differential tests, the deployment
tests, clippy and fmt. CI uploads the site (with coverage metrics in
`data/index.json`) as a build artifact, comments the deployment diff on pull
requests, and on `main` applies to production and commits the sanitized state;
metrics are never committed.

Fetching a snapshot:

```sh
curl 'https://laws.e-gov.go.jp/api/2/law_data/<law_revision_id>?response_format=xml' -o snapshots/<lawId>/<law_revision_id>.xml
```

## License

0BSD. Statute text is not subject to copyright (著作権法 第十三条).
