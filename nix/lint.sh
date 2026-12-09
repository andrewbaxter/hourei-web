# Formats and lints the repository:
#
#   Rust          rust-ai-lint (genemichaels formatting plus its checks)
#   Nix           nixfmt
#   site/         biome (formatting, lint fixes, lint) and tsc
#   Lean          trailing whitespace and final newlines
#
# Run by .githooks/pre-commit on what is being committed: formatting is fixed
# in the commit (and in the working tree where it matches the commit), and the
# commit stops on lint problems. By hand, `lint` formats the working tree. CI
# runs `lint --against <base>`, which fails if anything was not formatted.

against=""
if [ "${1:-}" = "--against" ]; then
  against=$2
fi
root=$(git rev-parse --show-toplevel)
cd "$root"
committing=${GIT_INDEX_FILE:+1}
status=0
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

if [ -n "$committing" ]; then
  mapfile -d '' files < <(git diff --cached --name-only --diff-filter=ACMR -z)
else
  mapfile -d '' files < <(git ls-files -z)
fi

# fix <path> <command...>: replaces <path> with what the command makes of it
# (stdin to stdout); when committing, in the index, and in the working tree
# too where that still matches the index.
fix() {
  local path=$1
  shift
  if [ -n "$committing" ]; then
    git show ":$path" >"$tmp/in"
  else
    cat "$path" >"$tmp/in"
  fi
  if ! "$@" <"$tmp/in" >"$tmp/out"; then
    echo "$path: cannot be formatted" >&2
    status=1
    return
  fi
  if cmp -s "$tmp/in" "$tmp/out"; then
    return
  fi
  if [ -n "$committing" ]; then
    local mode hash
    mode=$(git ls-files -s -- "$path" | cut -d' ' -f1)
    hash=$(git hash-object -w --path "$path" "$tmp/out")
    git update-index --cacheinfo "$mode,$hash,$path"
    if cmp -s "$tmp/in" "$path"; then
      cat "$tmp/out" >"$path"
    fi
  else
    cat "$tmp/out" >"$path"
  fi
}

site=()
for path in "${files[@]}"; do
  [ -f "$path" ] || continue
  case "$path" in
  *.nix) fix "$path" nixfmt - ;;
  *.lean) fix "$path" awk '{ sub(/[ \t\r]+$/, ""); print }' ;;
  site/*.js | site/*.ts | site/*.json | site/*.html)
    fix "$path" biome check --write --stdin-file-path="$path"
    site+=("$path")
    ;;
  esac
done
if [ "${#site[@]}" -gt 0 ]; then
  biome lint --error-on-warnings --no-errors-on-unmatched "${site[@]}" || status=1
  tsc -p site || status=1
fi

if [ -f Cargo.toml ]; then
  rust-ai-lint ${against:+--against "$against"} || status=1
fi

if [ -n "$against" ] && ! git diff --exit-code --stat; then
  echo "lint: the files above are not formatted; run lint and commit the result" >&2
  status=1
fi
exit "$status"
