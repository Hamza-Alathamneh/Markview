#!/usr/bin/env bash
set -euo pipefail

repo="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
usage() {
  echo 'Usage: ./install.sh [--check | --deps-only | --help]'
  echo '  --check      Check build and runtime requirements without installing anything.'
  echo '  --deps-only  Set up the dependencies without installing Markview.'
}
if (( $# > 1 )); then usage >&2; exit 2; fi
case "${1:-}" in
  --help|-h) usage; exit 0 ;;
  ''|--check|--deps-only) ;;
  *) usage >&2; exit 2 ;;
esac
if [[ -n "${SUDO_USER:-}" && $EUID == 0 ]]; then
  echo 'Run ./install.sh as your regular user. Only the package manager needs elevation.' >&2
  exit 1
fi
source "$repo/scripts/dependencies.sh"
if [[ $# -eq 1 ]]; then ensure_dependencies "$1"; exit 0; fi

bin="${XDG_BIN_HOME:-$HOME/.local/bin}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
app="$bin/markview-app"
target="${CARGO_TARGET_DIR:-$repo/target}"
link="$bin/markview"
icon="$data/icons/markview.png"
desktop="$data/applications/markview.desktop"

if [[ "$repo" -ef "$app" || "$repo/markview" -ef "$link" ]]; then
  echo "Choose an XDG_BIN_HOME separate from the checkout." >&2
  exit 1
fi
if [[ ( -L "$link" && "$(readlink -- "$link")" != markview-app/markview && "$(readlink -- "$link")" != "$app/markview" ) ||
      ( -e "$link" && ! -L "$link" ) || -L "$app" || -L "$app/markview-files" || -L "$app/markview-files/vendor" ]]; then
  echo "Conflicting file or symlink in $bin. Choose a different XDG_BIN_HOME." >&2
  exit 1
fi

ensure_dependencies install
node --no-deprecation -e 'if (!require(process.argv[1]).Notebook) process.exit(1)' \
  "$repo/markview-files/vendor/crossnote/engine.cjs"
echo "Building Markview with $(rustc --version)…"
cargo build --release --locked --manifest-path "$repo/Cargo.toml" --target-dir "$target"
"$target/release/markview" --help >/dev/null
mkdir -p "$app" "$data/icons" "$data/applications"
stage="$(mktemp -d "$app/.install.XXXXXXXX")"
trap 'rm -rf -- "$stage"' EXIT
install -m 755 "$target/release/markview" "$stage/markview"
mkdir -p "$app/markview-files"
install -m 644 "$repo"/markview-files/{en_words.txt.gz,icon.png} "$repo/LICENSE" "$app/markview-files/"
cp -a "$repo/markview-files/vendor" "$app/markview-files/"
mv -fT -- "$stage/markview" "$app/markview"
touch "$app/.markview-installed"
ln -sfnT markview-app/markview "$link"

install -m 644 "$repo/markview-files/icon.png" "$icon"
while IFS= read -r line; do
  case "$line" in
    Exec=*) printf 'Exec="%s" %%f\n' "${link//%/%%}" ;;
    TryExec=*) printf 'TryExec=%s\n' "$link" ;;
    Icon=*) printf 'Icon=%s\n' "$icon" ;;
    *) printf '%s\n' "$line" ;;
  esac
done < "$repo/markview-files/markview.desktop" > "$desktop"
if command -v update-desktop-database >/dev/null; then
  update-desktop-database "$data/applications" || true
fi

desktop_dir="$(xdg-user-dir DESKTOP 2>/dev/null || true)"
desktop_dir="${desktop_dir:-$HOME/Desktop}"
if [[ -d "$desktop_dir" && "$desktop_dir" != "$HOME" ]]; then
  install -m 755 "$desktop" "$desktop_dir/markview.desktop"
fi
printf 'Installed Markview at %s\n' "$link"
if [[ ":$PATH:" != *":$bin:"* ]]; then
  printf 'Launch from the applications menu or add %s to PATH.\n' "$bin"
fi
