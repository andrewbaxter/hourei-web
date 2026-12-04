{
  description = "Japanese law encoded in Lean, with tooling to explore and evaluate it";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    crane.url = "github:ipetkov/crane";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, flake-utils, crane, rust-overlay }:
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
        # from the vendored dependencies.
        stageCrates = name: crates: pkgs.runCommand "horei-src-${name}" { } ''
          mkdir -p $out/crates
          cp ${./Cargo.lock} $out/Cargo.lock
          sed 's|^members = .*|members = [ ${lib.concatMapStringsSep ", " (c: "\\\"crates/${c}\\\"") crates} ]|' \
            ${./Cargo.toml} > $out/Cargo.toml
          ${lib.concatMapStrings (c: "cp -r ${./crates}/${c} $out/crates/${c}\n") crates}
        '';

        nativeSrc = stageCrates "native" [ "api" "eval" "cli" "server" "agents" ];
        wasmSrc = stageCrates "wasm" [ "api" "eval" "explorer" ];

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

        wasmArgs = common // {
          pname = "horei-wasm";
          cargoTomlContents = manifest "horei-explorer";
          src = wasmSrc;
          cargoExtraArgs = "--offline --target wasm32-unknown-unknown";
          CARGO_BUILD_TARGET = "wasm32-unknown-unknown";
          doCheck = false;
        };
        wasmDeps = craneLib.buildDepsOnly (wasmArgs // { pname = "horei-wasm-deps"; });

        leanCheck = pkgs.stdenv.mkDerivation {
          name = "horei-lean-check";
          src = ./lean;
          nativeBuildInputs = [ pkgs.lean4 ];
          buildPhase = ''
            export HOME=$TMPDIR
            lake build
          '';
          installPhase = ''
            mkdir -p $out
            cp .lake/build/corpus.json $out/
          '';
        };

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
        site = pkgs.runCommand "horei-site" { nativeBuildInputs = [ horei ]; } ''
          mkdir -p $out
          cp ${./site}/index.html ${./site}/index_test.html ${./site}/style.js ${./site}/style_test.js ${./site}/style_export.d.ts ${./site}/ai.js $out/
          cp -r ${horeiWasm}/pkg $out/pkg
          horei --corpus ${leanCheck}/corpus.json site --snapshots ${./snapshots} --out $out/data
        '';
      in {
        packages = {
          default = horei;
          inherit horei site;
          horei-wasm = horeiWasm;
          corpus = leanCheck;
        };

        checks = {
          lean = leanCheck;
          # Interpreter agrees with Lean on every #vector, and every rule has a form.
          rust = craneLib.cargoTest (nativeArgs // {
            pname = "horei-rust-check";
            cargoArtifacts = nativeDeps;
            HOREI_CORPUS = "${leanCheck}/corpus.json";
          });
          clippy = craneLib.cargoClippy (nativeArgs // {
            pname = "horei-clippy";
            cargoArtifacts = nativeDeps;
            cargoClippyExtraArgs = "--all-targets -- --deny warnings";
          });
          fmt = craneLib.cargoFmt (nativeArgs // { pname = "horei-fmt"; cargoExtraArgs = ""; });
        };

        devShells.default = pkgs.mkShell {
          packages = [
            pkgs.lean4
            toolchain
            pkgs.wasm-bindgen-cli
            pkgs.typescript
            pkgs.python3
            pkgs.curl
            pkgs.jq
          ];
          shellHook = ''
            echo "lean: $(lean --version 2>/dev/null || echo unavailable)"
            echo "Lean project: ./lean   (lake build)    Rust: cargo test / nix flake check"
          '';
        };
      });
}
