# rust-ai-lint (https://github.com/andrewbaxter/rust-ai-lint): formats changed
# Rust files with genemichaels and checks conventions. It runs inside the
# compiler, so it is built against the nixpkgs whose rustc it was written for
# (not the one default.nix pins) and brings that cargo and rustc along.
#
# Patched so a function marked `#[inline(never)]` is not asked to be inlined:
# the interpreter keeps its per-node steps out of line so each level of
# recursion uses a small stack frame.
let
  nixpkgs = builtins.fetchTarball {
    url = "https://github.com/NixOS/nixpkgs/archive/f3a73bcf5d1c5b75a66cf35a48957e30d41d647a.tar.gz";
    sha256 = "1w9mxci1wr015v8cgmqibwwb6nx9lqpi51jimkl61fylhbn7snx9";
  };
  src = builtins.fetchTarball {
    url = "https://github.com/andrewbaxter/rust-ai-lint/archive/a554dde2f5a77cbf128917591a2428c088163b8d.tar.gz";
    sha256 = "16g4dk1h6pj6p2s1xf7iyhvs8dl3zxm1izn677wppxqrg8xa1hg3";
  };
in
(import "${src}/default.nix" { pkgs = import nixpkgs { }; }).overrideAttrs (old: {
  patches = (old.patches or [ ]) ++ [ ./rust-ai-lint-inline-never.patch ];
})
