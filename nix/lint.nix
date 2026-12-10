# The `lint` program (lint.sh) with the tools it runs.
{
  pkgs,
  extraInputs ? [ ],
  env ? { },
}:
pkgs.writeShellApplication {
  name = "lint";
  runtimeInputs = [
    (import ./rust-ai-lint.nix)
    pkgs.nixfmt
    pkgs.git
    pkgs.gawk
    pkgs.coreutils
    pkgs.diffutils
  ]
  ++ extraInputs;
  runtimeEnv = env;
  text = builtins.readFile ./lint.sh;
}
