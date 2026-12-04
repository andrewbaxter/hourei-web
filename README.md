# 法令 in Lean — explorer, MCP server, deployment

The web side of [hourei](https://github.com/andrewbaxter/hourei), which encodes
Japanese law in Lean 4 with every definition tied to the e-Gov element it
implements. This repository turns that repository's export into a static
explorer with forms, an MCP server for AI assistants, a bring-your-own-key
assistant in the browser, and the Cloud Run deployment serving them at
<https://hourei.isandrew.com>.

`hourei` is a flake input. Its `packages.corpus` (the Lean build's
`corpus.json`) and `snapshots/` feed the site; its `horei-api` and
`horei-eval` crates are path dependencies under `laws/`, which nix builds fill
from the input and the dev shell symlinks to it. One pin, `flake.lock`, decides
both the corpus and the interpreter, so they cannot drift apart. To work
against a local checkout: `nix develop path:. --override-input hourei path:$PWD/../hourei`
(or point the `laws` symlink at it by hand).

Both repositories use SHA-256 object IDs. Nix's git fetcher (libgit2) cannot
open SHA-256 repositories, so every flake reference here is `path:.` (which
also copies untracked files; the builds take only what they name). The
`github:` fetcher requires SHA-1 commit IDs too, so the `hourei` input is
GitHub's tarball of one commit, locked by content hash: to move it, put the
new commit ID in `flake.nix` and run `nix flake update hourei --flake path:.`.

## Layout

```
crates/
  cli/                `horei`: check-vectors, list, form, eval, site
  explorer/           the explorer application (wasm): pages in Rust, calling presentation components
                      build.rs describes every component once → Rust glue + site/style_export.d.ts
  server/             `horei-server`: MCP over stdio or HTTP (htwrap), static host for the site
  deploy/             `horei-deploy`: the Cloud Run deployment as an adastra graph (Google provider via exterra)
laws/                 (generated symlink) the hourei input: crates/api, crates/eval, snapshots, lean
site/                 presentation layer: style.js (components + CSS-in-JS), style_test.js + index_test.html
                      (mock pages), ai.js (SDK loop), style_export.d.ts (generated contract); data/, pkg/ generated
nix/providers.nix     the Terraform provider pinned by version and checksum
flake.nix             crane builds (native, wasm, deploy staged separately), checks, site, image
```

## How it fits together

1. **Explorer.** `horei site` turns snapshots plus the export into JSON; the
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

2. **MCP.** `horei-server` exposes the corpus to AI assistants: `list_laws`,
   `list_rules`, `search` (statute text and declarations), `get_provision`,
   `get_declaration`, `get_form`, `evaluate`, plus each law as a resource. It
   reads the directory `horei site` writes, so hosted and local servers see
   exactly what the explorer shows. `mcp-stdio` is for local clients; `serve`
   answers MCP at `/mcp` (streamable HTTP, stateless) and serves the explorer
   from `--static`. The explorer's "AI integration" page carries VS Code and
   Cursor install links, the Claude Code command and a config snippet for the
   hosted URL. No database yet: the corpus fits in memory, and search is a
   scan; `good-ormning` comes in when there is state to keep.

3. **Browser assistant.** The explorer's "AI assistant" page takes an Anthropic
   API key (kept in `sessionStorage`, gone when the tab closes) and runs a
   streaming tool-use loop in the page with the same seven tools as the MCP
   server, implemented in JavaScript over the loaded data and the wasm
   interpreter. Requests go straight from the browser to the API with the
   user's key; nothing passes through the site's host. The SDK is loaded from
   esm.sh at a pinned version only when that page is opened, so the rest of the
   site has no third-party runtime dependency.

4. **Deployment** (`crates/deploy`). The explorer and the MCP endpoint are one
    Cloud Run service running `horei-server` from the image `nix build path:.#image`
    produces (`horei-server --static site` plus `/mcp`). The infrastructure is
    an [adastra](https://github.com/andrewbaxter/adastra) graph, and CI runs
    nothing else: the flake's checks, built before the image is pushed (so a
    failing test stops the deploy), the Cloud Run,
    Artifact Registry and IAM APIs, a Docker repository, the built and pushed image, a
    runtime service account with no roles (`<name>-run`), and the service
    (public through `invoker_iam_disabled`, which needs no `allUsers`
    binding and so survives domain-restricted sharing). Google resources come from the
    Terraform provider through exterra; `nix/providers.nix` pins the provider
    by version and checksum and the deploy crate's `build.rs` reads its schema
    to generate typed node builders, so the provider is fetched once and cached
    like any other store path (in CI every built store path is cached between
    runs). Builds are resources too (`nix.rs`): `horei-deploy` evaluates the
    flake's `image` and `deploy-checks` (all of `checks`) without building,
    and each derivation is an input of the node that builds it, so the graph
    sees a change exactly when nix would build something new, a test-only
    change rebuilds the checks and deploys nothing, and `diff` builds
    nothing. The pushed image is a custom resource: the archive's store hash is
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
    in the bucket (`--sanitized FILE` also writes it locally); pull requests
    run `diff --against-sanitized --comment`, which posts the result as a
    comment (and in the job summary) without reading the real state. A pull
    request's diff does not build, so it does not run the tests either; they
    run (and gate) the deploy on `main`. There are no keys: CI authenticates with GitHub's OIDC token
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
    capped at `--max-instances` (default 3); `nix build path:.#site` puts every
    asset except `index.html` under `_/<content hash>/` and writes brotli and
    gzip copies next to each compressible file, and `horei-server` serves
    `_/` as `immutable` for a year, everything else with `no-cache` and an
    ETag (so `index.html` is a 304 until a deploy changes it), picking the
    precompressed copy from `Accept-Encoding`. A cold visit transfers about a
    tenth of the uncompressed size; a repeat visit, one revalidation.

## Build

```sh
nix develop path:.               # Rust with wasm target, wasm-bindgen; links laws/ and exports HOREI_CORPUS
cargo test                       # explorer, server, CLI (interpreter vs vectors needs HOREI_CORPUS)
cargo run -p horei -- check-vectors
cargo run -p horei -- form '«銀行法».«登録拒否事由»'
cargo run -p horei -- site --snapshots laws/snapshots   # site/data from the snapshots and the corpus
cargo build --release -p horei-explorer --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir site/pkg --out-name horei \
  "$(cargo metadata --format-version 1 | jq -r .target_directory)/wasm32-unknown-unknown/release/horei_explorer.wasm"
python3 -m http.server -d site   # open http://localhost:8000/ (and /index_test.html#atoms for the style pages)
tsc -p site                      # components vs the generated declaration
cargo run -p horei-server -- --data site/data serve --static site   # same, plus MCP at /mcp
cargo run -p horei-server -- --data site/data mcp-stdio             # for local MCP clients
```

Deploying, from the repository root (it evaluates `path:.`; `--flake` for
another) — what CI runs:

```sh
# No keys: the state store uses gcloud application default credentials (or
# GOOGLE_APPLICATION_CREDENTIALS); the provider and the image push use a token.
export GOOGLE_OAUTH_ACCESS_TOKEN=$(gcloud auth print-access-token)
export HOREI_GCP_PROJECT=P HOREI_STATE_BUCKET=B HOREI_STATE_KEY=prefix/state   # bucket must exist
nix run path:.#horei-deploy -- diff                      # evaluates only
nix run path:.#horei-deploy -- apply                     # builds checks and image if changed, pushes, deploys
nix run path:.#horei-deploy -- url
nix run path:.#horei-deploy -- diff --against-sanitized  # what CI does on PRs (plus --comment)
nix run path:.#horei-deploy -- destroy
```

`--skip-checks` deploys without building the checks; `--image ARCHIVE` pushes
an existing archive instead of building the flake's image. Testing without a
registry or a bucket: `--image-ref us-docker.pkg.dev/cloudrun/container/hello`
runs a public image instead of pushing one, and `--state-file state.json` keeps
the state locally. `cargo test -p horei-deploy` covers the graph with mock
resources and the sanitized round trip; with `fake-gcs-server`, `registry`
(distribution) and `skopeo` on PATH (the dev shell) it also exercises the GCS
store and, given `HOREI_TEST_IMAGE=$(nix build path:.#image --print-out-paths)`,
pushes the real image into a throwaway local registry.

Or all at once: `nix build path:.#site` produces the deployable directory, and
`nix flake check path:.` runs the explorer and server tests, the deployment tests,
clippy and fmt (the Lean build and the differential tests run in hourei). CI only
runs `horei-deploy`: the deployment diff as a comment on pull requests, and on
`main` the apply, which builds the checks and the image. Coverage metrics live in
the site (`data/index.json`, served at `/data/index.json`) and are never committed.

## License

0BSD. Statute text is not subject to copyright (著作権法 第十三条).
