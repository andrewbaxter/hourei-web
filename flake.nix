{
  description = "Japanese law encoded in Lean, with tooling to explore and evaluate it";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, flake-utils }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        pkgs = nixpkgs.legacyPackages.${system};
      in {
        devShells.default = pkgs.mkShell {
          packages = [
            pkgs.lean4
            pkgs.python3
            pkgs.curl
            pkgs.jq
          ];
          shellHook = ''
            echo "lean: $(lean --version 2>/dev/null || echo unavailable)"
            echo "Lean project: ./lean   (lake build)"
          '';
        };

        checks.lean = pkgs.stdenv.mkDerivation {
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
      });
}
