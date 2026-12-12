# Formats and lints the repository:
#
#   Rust          rust-ai-lint (genemichaels formatting plus its checks)
#   Nix           nixfmt
#   site/         biome (formatting, lint fixes, lint) and tsc
#   Lean          trailing whitespace and final newlines
#
# Run by .githooks/pre-commit on what is being committed: formatting is fixed
# in the commit (and in the working tree where it matches the commit), and the
# commit stops on lint problems. rust-ai-lint also keeps comments as they were
# in HEAD, so comments change only in commits that change nothing else. By
# hand, `lint` formats the working tree.
#
# CI runs `lint --check` on a clean checkout: every Rust file counts as
# changed (against HEAD, so no comment is touched), and it fails on any lint
# problem or anything that was not formatted.

check=""
if [ "${1:-}" = "--check" ]; then
  check=1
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
  if [ -n "$check" ]; then
    # A trailing newline makes a file count as changed; formatting drops it.
    while IFS= read -r -d '' path; do
      echo >>"$path"
    done < <(git ls-files -z '*.rs')
  fi
  # rust-ai-lint always builds into ./target/rust-ai-lint; keep that under nosync/.
  if [ ! -e target ]; then mkdir -p nosync/target && ln -s nosync/target target; fi
  rust-ai-lint || status=1
fi

if [ -n "$check" ] && ! git diff --exit-code --stat; then
  echo "lint: the files above are not formatted; run lint and commit the result" >&2
  status=1
fi
exit "$status"
