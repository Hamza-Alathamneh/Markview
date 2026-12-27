#!/usr/bin/env bash
set -euo pipefail

usage() {
  echo 'Usage: ./uninstall.sh [--purge | --help]'
  echo '  --purge  Also delete Markview settings. Shared dependencies are always retained.'
}
if (( $# > 1 )); then usage >&2; exit 2; fi
case "${1:-}" in
  --help|-h) usage; exit 0 ;;
  ''|--purge) ;;
  *) usage >&2; exit 2 ;;
esac
if [[ -n "${SUDO_USER:-}" && $EUID == 0 ]]; then
  echo 'Run ./uninstall.sh as the user who installed Markview.' >&2
  exit 1
fi
bin="${XDG_BIN_HOME:-$HOME/.local/bin}"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
app="$bin/markview-app"
link="$bin/markview"
desktop="$data/applications/markview.desktop"
if [[ -L "$app" || -L "$app/markview-files" || -L "$app/markview-files/vendor" || -f "$app/Cargo.toml" ]]; then
  echo "Refusing to remove a checkout or linked directory at $app." >&2
  exit 1
fi
if [[ -L "$link" && ( "$(readlink -- "$link")" == markview-app/markview || "$(readlink -- "$link")" == "$app/markview" ) ]]; then
  rm -f -- "$link"
elif [[ ! -f "$app/.markview-installed" ]]; then
  echo "No Markview installation found in $bin."
  if [[ "${1:-}" == --purge ]]; then rm -f -- "${XDG_CONFIG_HOME:-$HOME/.config}/Markview/settings.json"; fi
  exit 0
fi

desktop_dir="$(xdg-user-dir DESKTOP 2>/dev/null || true)"
desktop_dir="${desktop_dir:-$HOME/Desktop}"
if [[ "$desktop_dir" != "$HOME" ]] && cmp -s "$desktop" "$desktop_dir/markview.desktop"; then
  rm -f -- "$desktop_dir/markview.desktop"
fi
rm -f -- "$desktop" "$data/icons/markview.png"
if command -v update-desktop-database >/dev/null && [[ -d "$data/applications" ]]; then
  update-desktop-database "$data/applications" || true
fi

# Leave checkouts, local development files and user documents intact.
if [[ -f "$app/.markview-installed" || -f "$app/markview-files/vendor/crossnote/engine.cjs" ]]; then
  rm -f -- "$app/markview" "$app/.markview-installed" "$app"/markview-files/{icon.png,en_words.txt.gz,LICENSE}
  rm -rf -- "$app"/markview-files/vendor/{crossnote,tailwind}
  rmdir -- "$app/markview-files/vendor" "$app/markview-files" "$app" 2>/dev/null || true
fi
if [[ "${1:-}" == --purge ]]; then
  rm -f -- "${XDG_CONFIG_HOME:-$HOME/.config}/Markview/settings.json"
fi
echo "Removed Markview. Shared dependencies and Cargo caches were left in place."
