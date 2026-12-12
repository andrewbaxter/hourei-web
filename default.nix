# The builds, as plain Nix (no flake: this repository and hourei use SHA-256
# object IDs, which flakes' git fetcher cannot read, so everything here takes
# its source from the working tree). hourei is the `laws/` submodule;
# `--arg laws /path/to/hourei` builds against another checkout.
#
#   nix-build -A image          the container Cloud Run runs
#   nix-build -A site           the static explorer
#   nix-build -A checks         every check (-A checks.deploy for one); what
#                               horei-deploy builds before pushing
#   nix-build -A horei-deploy   the deployment program
#   nix-build -A lint           formatting and lint (nix/lint.sh), also the
#                               pre-commit hook (.githooks) and a CI job
#
# To move a pin, change its revision and set its hash from
# `nix-prefetch-url --unpack <url>` (or build once with an empty hash and
# take the one the error reports).
{
  system ? builtins.currentSystem,
  laws ? ./laws,
}:
let
  nixpkgs = builtins.fetchTarball {
    url = "https://github.com/NixOS/nixpkgs/archive/c555305170f8bdcc9d420912c04cdf3d6d61d08c.tar.gz";
    sha256 = "sha256-P2MPChVGraSc3Lt8RCUpTwu07reSinLxqmVV/rzq2io=";
  };
  crane = builtins.fetchTarball {
    url = "https://github.com/ipetkov/crane/archive/5b11710bb76ad7a97764dc630775a89d34d8c019.tar.gz";
    sha256 = "sha256-YWX0RjFUUEPLpV0YAtHc9YNWkcR8Y7RDJ97E5Dmo5gE=";
  };
  pkgs = import nixpkgs { inherit system; };
  lib = pkgs.lib;
  # nixpkgs' Rust toolchain, whose standard library includes
  # wasm32-unknown-unknown.
  craneLib = import crane { inherit pkgs; };
  # hourei's workspace manifest and crates (Rust sources only).
  lawsSrc = craneLib.cleanCargoSource laws;

  # A source tree holding only the named crates, with the workspace
  # manifest's member list cut down to match. Each build target (native
  # server/CLI, browser wasm) compiles exactly the crates it ships.
  # The full Cargo.lock is kept; cargo re-resolves the subset offline
  # from the vendored dependencies. Each crate is its own store path, so
  # a change to one rebuilds only what ships it (a deploy-only change
  # leaves the image alone). `laws/` is hourei's workspace (manifest and
  # crates), where the path dependencies point.
  stageCrates =
    name: crates:
    pkgs.runCommand "horei-src-${name}" { } ''
      mkdir -p $out/crates $out/laws
      cp ${lawsSrc}/Cargo.toml $out/laws/Cargo.toml
      cp -r ${lawsSrc}/crates $out/laws/crates
      cp ${./Cargo.lock} $out/Cargo.lock
      sed 's|^members = .*|members = [ ${
        lib.concatMapStringsSep ", " (c: "\\\"crates/${c}\\\"") crates
      } ]|' \
        ${./Cargo.toml} > $out/Cargo.toml
      ${lib.concatMapStrings (c: "cp -r ${./crates + "/${c}"} $out/crates/${c}\n") crates}
      ${lib.optionalString (lib.elem "explorer" crates) ''
        mkdir -p $out/site
        cp ${./site/icons.json} $out/site/icons.json
      ''}
    '';

  # The icon font: Material Symbols Outlined (Apache-2.0) from Google's
  # repository, pinned, cut down to the icons site/icons.json names (the
  # explorer's build.rs turns the same file into site/icons.js, so the code
  # and the font cannot disagree). Every name must have the codepoint
  # upstream gives it; the weight, grade and optical size are fixed at
  # their defaults, keeping only the fill axis.
  iconFont =
    let
      rev = "10ecc14790612ca8fd164e3f4ffe9c16fc50d5b7";
      base = "https://raw.githubusercontent.com/google/material-design-icons/${rev}";
      variable = "${base}/variablefont/MaterialSymbolsOutlined%5BFILL%2CGRAD%2Copsz%2Cwght%5D";
      font = pkgs.fetchurl {
        name = "material-symbols-outlined.woff2";
        url = "${variable}.woff2";
        sha256 = "1vy6pp6sl4sabgm5bdwga5vnjcrd3h4s3lgiihjv15k3l09qbq1s";
      };
      codepoints = pkgs.fetchurl {
        name = "material-symbols-outlined.codepoints";
        url = "${variable}.codepoints";
        sha256 = "1pkg02v7qli9kyx3y4kzb9mqhxb071fy9b05rybg8qqvbag4sh57";
      };
      license = pkgs.fetchurl {
        name = "material-symbols-LICENSE";
        url = "${base}/LICENSE";
        sha256 = "1gfqk429ns1aw40spi0bdwbpssmyznnzrakc56paf2aizrzy3laq";
      };
      icons = builtins.fromJSON (builtins.readFile ./site/icons.json);
    in
    pkgs.runCommand "horei-icon-font"
      {
        nativeBuildInputs = [
          (pkgs.python3.withPackages (p: [
            p.fonttools
            p.brotli
          ]))
        ];
      }
      ''
        ${lib.concatStrings (
          lib.mapAttrsToList (name: cp: ''
            grep -qx '${name} ${cp}' ${codepoints} || {
              echo "site/icons.json: ${name} is not U+${cp} in Material Symbols ($(grep "^${name} " ${codepoints} || echo 'no such icon'))" >&2
              exit 1
            }
          '') icons
        )}
        mkdir $out
        fonttools varLib.instancer ${font} wght=400 GRAD=0 opsz=24 -o instanced.ttf
        pyftsubset instanced.ttf \
          --unicodes=${lib.concatMapStringsSep "," (cp: "U+${cp}") (lib.attrValues icons)} \
          --layout-features= --no-hinting --desubroutinize \
          --flavor=woff2 --output-file=$out/icons.woff2
        cp ${license} $out/icons-LICENSE.txt
      '';

  nativeSrc = stageCrates "native" [
    "cli"
    "server"
  ];
  deploySrc = stageCrates "deploy" [ "deploy" ];
  # The Google Terraform provider, pinned in nix/providers.nix; the deploy
  # crate reads its schema at build time and drives it at run time.
  providers = import ./nix/providers.nix { inherit pkgs; };
  wasmSrc = stageCrates "wasm" [ "explorer" ];

  # Staged sources are derivations, so crane cannot read their manifests
  # at evaluation time; vendor from the committed lock and name things
  # explicitly.
  vendorDir = craneLib.vendorCargoDeps { cargoLock = ./Cargo.lock; };
  # Crate manifests inherit from the workspace, which crane would have
  # to read from the staged source; hand it a self-contained stand-in.
  manifest = name: ''
    [package]
    name = "${name}"
    version = "0.1.0"
  '';
  common = {
    strictDeps = true;
    cargoVendorDir = vendorDir;
    version = "0.1.0";
  };

  nativeArgs = common // {
    pname = "horei";
    cargoTomlContents = manifest "horei";
    src = nativeSrc;
    cargoExtraArgs = "--offline";
  };
  nativeDeps = craneLib.buildDepsOnly (nativeArgs // { pname = "horei-native-deps"; });

  # The deployment program: adastra graph driving the Google provider.
  # Its build script reads the provider's schema, so the provider is a
  # build input; the runtime also needs it, plus skopeo for image pushes.
  deployArgs = common // {
    pname = "horei-deploy";
    cargoTomlContents = manifest "horei-deploy";
    src = deploySrc;
    cargoExtraArgs = "--offline";
    HOREI_PROVIDERS = "${providers}";
  };
  deployDeps = craneLib.buildDepsOnly (deployArgs // { pname = "horei-deploy-deps"; });
  horeiDeploy = craneLib.buildPackage (
    deployArgs
    // {
      cargoArtifacts = deployDeps;
      doCheck = false;
      nativeBuildInputs = [ pkgs.makeWrapper ];
      postInstall = ''
        wrapProgram $out/bin/horei-deploy \
          --set-default HOREI_PROVIDERS ${providers} \
          --set-default SSL_CERT_FILE ${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt \
          --prefix PATH : ${lib.makeBinPath [ pkgs.skopeo ]}
      '';
    }
  );

  wasmArgs = common // {
    pname = "horei-wasm";
    cargoTomlContents = manifest "horei-explorer";
    src = wasmSrc;
    cargoExtraArgs = "--offline --target wasm32-unknown-unknown";
    CARGO_BUILD_TARGET = "wasm32-unknown-unknown";
    # The interpreter recurses on the IR. horei-eval allows 1,000 nested
    # calls in the browser; with the default 1 MiB stack, recursion
    # near 900 calls overflows into (and corrupts) the heap.
    CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS = "-C link-arg=-zstack-size=16777216";
    # nixpkgs' rustc links wasm with an external lld.
    nativeBuildInputs = [ pkgs.lld ];
    doCheck = false;
  };
  wasmDeps = craneLib.buildDepsOnly (wasmArgs // { pname = "horei-wasm-deps"; });

  horei = craneLib.buildPackage (
    nativeArgs
    // {
      cargoArtifacts = nativeDeps;
      # The tests run in checks.rust.
      doCheck = false;
    }
  );

  horeiWasm = craneLib.buildPackage (
    wasmArgs
    // {
      cargoArtifacts = wasmDeps;
      nativeBuildInputs = wasmArgs.nativeBuildInputs ++ [ pkgs.wasm-bindgen-cli ];
      installPhaseCommand = ''
        mkdir -p $out
        wasm-bindgen --target web --out-dir $out/pkg --out-name horei \
          target/wasm32-unknown-unknown/release/horei_explorer.wasm
      '';
    }
  );
  # The static explorer: assets and the wasm interpreter. The corpus
  # content is not part of it: the server loads the version hourei last
  # published, so the site follows the corpus without being rebuilt.
  # Everything but index.html lives under `_/<content hash>/`, which the
  # server caches forever; index.html (revalidated by ETag) points there,
  # so a deploy changes the URLs instead of relying on expiry.
  # Compressible files get brotli and gzip copies the server picks from
  # Accept-Encoding, so it never compresses at request time.
  site =
    pkgs.runCommand "horei-site"
      {
        nativeBuildInputs = [
          pkgs.brotli
          pkgs.gzip
        ];
      }
      ''
        mkdir assets
        cp ${./site}/index_test.html ${./site}/style.js ${./site}/style_test.js ${./site}/style_export.d.ts ${./site}/ai.js assets/
        cp ${./site}/icons.js ${iconFont}/icons.woff2 ${iconFont}/icons-LICENSE.txt assets/
        cp -r ${horeiWasm}/pkg assets/pkg
        chmod -R u+w assets
        H=$(cd assets && find . -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -c1-16)
        mkdir -p $out/_
        mv assets $out/_/$H
        cp ${./site}/index.html $out/index.html
        chmod u+w $out/index.html
        substituteInPlace $out/index.html \
          --replace-fail 'src="icons.js"' "src=\"_/$H/icons.js\"" \
          --replace-fail 'src="style.js"' "src=\"_/$H/style.js\"" \
          --replace-fail 'src="ai.js"' "src=\"_/$H/ai.js\"" \
          --replace-fail '"./pkg/' "\"./_/$H/pkg/"
        find $out -type f \( -name '*.html' -o -name '*.js' -o -name '*.json' -o -name '*.wasm' -o -name '*.css' -o -name '*.svg' -o -name '*.ts' \) -print0 |
          while IFS= read -r -d "" f; do
            brotli -q 11 -k -o "$f.br" "$f"
            gzip -9 -n -k "$f"
            for c in "$f.br" "$f.gz"; do
              [ "$(stat -c %s "$c")" -lt "$(stat -c %s "$f")" ] || rm "$c"
            done
          done
      '';
  # The container Cloud Run runs: horei-server serving the explorer and
  # MCP at /mcp. Pushed by horei-deploy; the tag is the store hash.
  image = pkgs.dockerTools.buildLayeredImage {
    name = "horei";
    tag = "latest";
    contents = [ pkgs.cacert ];
    config = {
      # The content store comes from HOREI_CONTENT, which the Cloud Run
      # service sets (see crates/deploy/src/graph.rs).
      Cmd = [
        "${horei}/bin/horei-server"
        "serve"
        "--listen"
        "0.0.0.0:8080"
        "--static"
        "${site}"
      ];
      ExposedPorts = {
        "8080/tcp" = { };
      };
    };
  };
  # The deploy crate's build reads the provider schema, so rust-ai-lint's
  # build of the workspace needs it too.
  lint = import ./nix/lint.nix {
    inherit pkgs;
    extraInputs = [
      pkgs.biome
      pkgs.typescript
    ];
    env.HOREI_PROVIDERS = "${providers}";
  };
  checks = {
    # The CLI and server tests (the interpreter's tests against Lean run in
    # hourei). The server's content tests run against a fake bucket.
    rust = craneLib.cargoTest (
      nativeArgs
      // {
        pname = "horei-rust-check";
        cargoArtifacts = nativeDeps;
        nativeBuildInputs = [ pkgs.fake-gcs-server ];
      }
    );
    clippy = craneLib.cargoClippy (
      nativeArgs
      // {
        pname = "horei-clippy";
        cargoArtifacts = nativeDeps;
        cargoClippyExtraArgs = "--all-targets -- --deny warnings";
      }
    );
    # Deployment graph ordering with mocks, the sanitized-state round
    # trip, the GCS store against fake-gcs-server, and a push of the real
    # image into a local registry.
    deploy = craneLib.cargoTest (
      deployArgs
      // {
        pname = "horei-deploy-check";
        cargoArtifacts = deployDeps;
        nativeBuildInputs = [
          pkgs.fake-gcs-server
          pkgs.distribution
          pkgs.skopeo
        ];
        HOREI_TEST_IMAGE = "${image}";
        # reqwest loads system roots at client construction; the sandbox has none.
        SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
      }
    );
    deploy-clippy = craneLib.cargoClippy (
      deployArgs
      // {
        pname = "horei-deploy-clippy";
        cargoArtifacts = deployDeps;
        cargoClippyExtraArgs = "--all-targets -- --deny warnings";
      }
    );
  };
in
{
  inherit
    horei
    site
    providers
    image
    lint
    iconFont
    ;
  default = horei;
  horei-wasm = horeiWasm;
  horei-deploy = horeiDeploy;
  # Every check, as one thing to build (horei-deploy builds it before pushing
  # the image, so a failing check stops the deployment); each is also an
  # attribute of it.
  checks = lib.extendDerivation true checks (
    pkgs.linkFarm "horei-checks" (lib.mapAttrsToList (name: path: { inherit name path; }) checks)
  );
  shell = pkgs.mkShell {
    packages = [
      pkgs.cargo
      pkgs.rustc
      pkgs.clippy
      pkgs.lld
      pkgs.wasm-bindgen-cli
      pkgs.typescript
      pkgs.skopeo
      pkgs.fake-gcs-server
      pkgs.distribution
      pkgs.python3
      pkgs.curl
      pkgs.jq
      pkgs.biome
      lint
    ];
    HOREI_PROVIDERS = "${providers}";
    shellHook = ''
      # Format and lint on commit (.githooks/pre-commit).
      if git rev-parse --git-dir >/dev/null 2>&1; then
        git config core.hooksPath .githooks
      fi
      if [ ! -e laws/Cargo.toml ]; then
        echo "laws/ (hourei) is not checked out: git submodule update --init" >&2
      fi
      echo "Rust: cargo test   All: nix-build -A checks"
    '';
  };
}
