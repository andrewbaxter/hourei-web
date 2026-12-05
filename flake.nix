{
  description = "Explorer, MCP server and deployment for the hourei Lean corpus";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    crane.url = "github:ipetkov/crane";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # The law: Lean encodings (its packages.corpus is the export), snapshots,
    # and the horei-api / horei-eval crates, used by path from laws/. This one
    # pin decides both the corpus and the interpreter. The repository is
    # SHA-256, which neither the git fetcher (libgit2) nor the github: fetcher
    # (it requires 40-digit SHA-1 commit IDs) takes, so it is GitHub's tarball
    # of one commit: immutable, and locked by content hash. To move it, put
    # the new commit ID here and run `nix flake update hourei --flake path:.`.
    hourei = {
      url = "https://github.com/andrewbaxter/hourei/archive/cc008b9fc4dd3aadafbc64274a347516214f26bf03c545897e9835b013c918d7.tar.gz";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.flake-utils.follows = "flake-utils";
      inputs.crane.follows = "crane";
      inputs.rust-overlay.follows = "rust-overlay";
    };
  };

  outputs = { self, nixpkgs, flake-utils, crane, rust-overlay, hourei }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        pkgs = import nixpkgs {
          inherit system;
          overlays = [ rust-overlay.overlays.default ];
        };
        lib = pkgs.lib;

        toolchain = pkgs.rust-bin.stable.latest.minimal.override {
          extensions = [ "clippy" "rustfmt" ];
          targets = [ "wasm32-unknown-unknown" ];
        };
        craneLib = (crane.mkLib pkgs).overrideToolchain toolchain;

        # A source tree holding only the named crates, with the workspace
        # manifest's member list cut down to match. Each build target (native
        # server/CLI, browser wasm) compiles exactly the crates it ships.
        # The full Cargo.lock is kept; cargo re-resolves the subset offline
        # from the vendored dependencies. Each crate is its own store path, so
        # a change to one rebuilds only what ships it (a deploy-only change
        # leaves the image alone). `laws/` is the hourei input's
        # workspace (manifest and crates), where the path dependencies point.
        stageCrates = name: crates: pkgs.runCommand "horei-src-${name}" { } ''
          mkdir -p $out/crates $out/laws
          cp ${hourei}/Cargo.toml $out/laws/Cargo.toml
          cp -r ${hourei}/crates $out/laws/crates
          cp ${./Cargo.lock} $out/Cargo.lock
          sed 's|^members = .*|members = [ ${lib.concatMapStringsSep ", " (c: "\\\"crates/${c}\\\"") crates} ]|' \
            ${./Cargo.toml} > $out/Cargo.toml
          ${lib.concatMapStrings (c: "cp -r ${./crates + "/${c}"} $out/crates/${c}\n") crates}
        '';

        allCrates = [ "cli" "server" "explorer" "deploy" ];
        nativeSrc = stageCrates "native" [ "cli" "server" ];
        deploySrc = stageCrates "deploy" [ "deploy" ];
        allSrc = stageCrates "all" allCrates;
        # The Google Terraform provider, pinned in nix/providers.nix; the deploy
        # crate reads its schema at build time and drives it at run time.
        providers = import ./nix/providers.nix { inherit pkgs; };
        wasmSrc = stageCrates "wasm" [ "explorer" ];

        # Staged sources are derivations, so crane cannot read their manifests
        # at evaluation time; vendor from the committed lock and name things
        # explicitly.
        vendorDir = craneLib.vendorCargoDeps { src = ./.; cargoLock = ./Cargo.lock; };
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
        horeiDeploy = craneLib.buildPackage (deployArgs // {
          cargoArtifacts = deployDeps;
          doCheck = false;
          nativeBuildInputs = [ pkgs.makeWrapper ];
          postInstall = ''
            wrapProgram $out/bin/horei-deploy \
              --set-default HOREI_PROVIDERS ${providers} \
              --set-default SSL_CERT_FILE ${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt \
              --prefix PATH : ${lib.makeBinPath [ pkgs.skopeo ]}
          '';
        });

        wasmArgs = common // {
          pname = "horei-wasm";
          cargoTomlContents = manifest "horei-explorer";
          src = wasmSrc;
          cargoExtraArgs = "--offline --target wasm32-unknown-unknown";
          CARGO_BUILD_TARGET = "wasm32-unknown-unknown";
          doCheck = false;
        };
        wasmDeps = craneLib.buildDepsOnly (wasmArgs // { pname = "horei-wasm-deps"; });

        corpus = hourei.packages.${system}.corpus;
        snapshots = "${hourei}/snapshots";

        horei = craneLib.buildPackage (nativeArgs // {
          cargoArtifacts = nativeDeps;
          # The differential tests need the corpus; they run in checks.rust.
          doCheck = false;
        });

        horeiWasm = craneLib.buildPackage (wasmArgs // {
          cargoArtifacts = wasmDeps;
          nativeBuildInputs = [ pkgs.wasm-bindgen-cli ];
          installPhaseCommand = ''
            mkdir -p $out
            wasm-bindgen --target web --out-dir $out/pkg --out-name horei \
              target/wasm32-unknown-unknown/release/horei_explorer.wasm
          '';
        });
        # The static explorer: assets, generated statute data, wasm interpreter.
        # Everything but index.html lives under `_/<content hash>/`, which the
        # server caches forever; index.html (revalidated by ETag) points there,
        # so a deploy changes the URLs instead of relying on expiry.
        # Compressible files get brotli and gzip copies the server picks from
        # Accept-Encoding, so it never compresses at request time.
        site = pkgs.runCommand "horei-site" { nativeBuildInputs = [ horei pkgs.brotli pkgs.gzip ]; } ''
          mkdir assets
          cp ${./site}/index_test.html ${./site}/style.js ${./site}/style_test.js ${./site}/style_export.d.ts ${./site}/ai.js assets/
          cp -r ${horeiWasm}/pkg assets/pkg
          chmod -R u+w assets
          horei --corpus ${corpus}/corpus.json site --snapshots ${snapshots} --out assets/data
          H=$(cd assets && find . -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -c1-16)
          mkdir -p $out/_
          mv assets $out/_/$H
          ln -s _/$H/data $out/data
          cp ${./site}/index.html $out/index.html
          chmod u+w $out/index.html
          substituteInPlace $out/index.html \
            --replace-fail 'window.HOREI_ASSETS = "";' "window.HOREI_ASSETS = \"_/$H/\";" \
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
            Cmd = [
              "${horei}/bin/horei-server"
              "--data" "${site}/data"
              "serve" "--listen" "0.0.0.0:8080" "--static" "${site}"
            ];
            ExposedPorts = { "8080/tcp" = { }; };
          };
        };
        checks = {
          # Amendments and bills, on the made-up statute hourei keeps for
          # this: every view gets its own data, and every citation resolves
          # in the text of the revision the view names.
          views = pkgs.runCommand "horei-views-check" { nativeBuildInputs = [ horei ]; } ''
            horei --corpus ${corpus}/fixture.json site --snapshots ${hourei}/lean/Fixture/snapshots --out $out
            test -f "$out/view/令和六年改正/index.json"
          '';
          # The CLI and server tests (the interpreter against the corpus runs
          # in hourei; here it checks the pinned corpus still loads and runs).
          rust = craneLib.cargoTest (nativeArgs // {
            pname = "horei-rust-check";
            cargoArtifacts = nativeDeps;
            HOREI_CORPUS = "${corpus}/corpus.json";
          });
          clippy = craneLib.cargoClippy (nativeArgs // {
            pname = "horei-clippy";
            cargoArtifacts = nativeDeps;
            cargoClippyExtraArgs = "--all-targets -- --deny warnings";
          });
          fmt = craneLib.cargoFmt (nativeArgs // { pname = "horei-fmt"; src = allSrc; cargoExtraArgs = ""; });
          # Deployment graph ordering with mocks, the sanitized-state round
          # trip, the GCS store against fake-gcs-server, and a push of the real
          # image into a local registry.
          deploy = craneLib.cargoTest (deployArgs // {
            pname = "horei-deploy-check";
            cargoArtifacts = deployDeps;
            nativeBuildInputs = [ pkgs.fake-gcs-server pkgs.distribution pkgs.skopeo ];
            HOREI_TEST_IMAGE = "${image}";
            # reqwest loads system roots at client construction; the sandbox has none.
            SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
          });
          deploy-clippy = craneLib.cargoClippy (deployArgs // {
            pname = "horei-deploy-clippy";
            cargoArtifacts = deployDeps;
            cargoClippyExtraArgs = "--all-targets -- --deny warnings";
          });
        };
      in {
        packages = {
          default = horei;
          inherit horei site providers image;
          horei-wasm = horeiWasm;
          horei-deploy = horeiDeploy;
          inherit corpus;
          # Every check, as one thing to build: horei-deploy builds it before
          # pushing the image, so a failing check stops the deployment.
          deploy-checks = pkgs.linkFarm "horei-checks"
            (lib.mapAttrsToList (name: path: { inherit name path; }) checks);
        };

        inherit checks;

        devShells.default = pkgs.mkShell {
          packages = [
            toolchain
            pkgs.wasm-bindgen-cli
            pkgs.typescript
            pkgs.skopeo
            pkgs.fake-gcs-server
            pkgs.distribution
            pkgs.python3
            pkgs.curl
            pkgs.jq
          ];
          HOREI_PROVIDERS = "${providers}";
          HOREI_CORPUS = "${corpus}/corpus.json";
          # laws/ is where the path dependencies point: the pinned input,
          # unless it was pointed somewhere else (a local hourei checkout).
          shellHook = ''
            if [ ! -e laws ] || readlink laws | grep -q '^/nix/store/'; then
              ln -sfn ${hourei} laws
            fi
            echo "laws -> $(readlink laws)   Rust: cargo test / nix flake check"
          '';
        };
      });
}
