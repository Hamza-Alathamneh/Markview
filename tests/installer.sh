#!/usr/bin/env bash
# Exercise first-run installation without network access or real system changes.
set -euo pipefail
repo="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)"
root="$(mktemp -d)"
trap 'rm -rf -- "$root"' EXIT
mkdir -p "$root/tools"
for utility in bash sh dirname mktemp rm ln; do
  ln -s "$(command -v "$utility")" "$root/tools/$utility"
done

# The child PATH contains only test doubles and the utilities above.
cat > "$root/tools/package" <<'EOF'
#!/bin/bash
set -eu
echo "${0##*/} $*" >> "$HOME/calls"
[[ "$1" != update ]] || exit 0
if [[ -f "$HOME/fail" ]]; then exit 42; fi
for command in cc ld pkg-config node fc-list xdg-open xdg-user-dir update-desktop-database; do
  ln -sf /bin/true "$HOME/bin/$command"
done
if [[ " $* " == *" rust "* ]]; then
  ln -sf "$tools/version" "$HOME/bin/rustc"
  ln -sf "$tools/version" "$HOME/bin/cargo"
fi
EOF
cat > "$root/tools/version" <<'EOF'
#!/bin/bash
echo "${0##*/} 1.100.0"
EOF
cat > "$root/tools/sudo" <<'EOF'
#!/bin/bash
exec "$@"
EOF
cat > "$root/tools/curl" <<'EOF'
#!/bin/bash
[[ "$*" == *https://sh.rustup.rs* ]] || exit 1
echo 'ln -s "$tools/mock-rustup" "$HOME/bin/rustup"' > "${!#}"
EOF
cat > "$root/tools/mock-rustup" <<'EOF'
#!/bin/bash
case "$1" in
  which) exit 1 ;;
  toolchain)
    [[ "$2 $3" == 'install stable' ]] || exit 1
    echo "$*" >> "$HOME/calls"
    ln -sf "$tools/version" "$HOME/bin/rustc"
    ln -sf "$tools/version" "$HOME/bin/cargo" ;;
  *) exit 1 ;;
esac
EOF
chmod +x "$root/tools"/{package,version,sudo,curl,mock-rustup}
for manager in dnf apt-get pacman; do
  ln -s package "$root/tools/$manager"
  mkdir -p "$root/$manager/bin"
  (
    export HOME="$root/$manager" tools="$root/tools" test_manager="$manager"
    export PATH="$HOME/bin:$tools" CARGO_HOME="$HOME/.cargo"
    source "$repo/scripts/dependencies.sh"
    package_manager() { echo "$test_manager"; }
    if ensure_dependencies --check; then exit 1; fi
    [[ ! -e "$HOME/calls" ]]
    ensure_dependencies --deps-only
    before="$(< "$HOME/calls")"
    [[ "$before" == *nodejs* && "$before" == *webkit* && "$before" == *fontconfig* ]]
    case "$manager" in
      dnf) [[ "$before" == *"rust cargo"* && "$before" == *"gtk3-devel"* ]] ;;
      apt-get) [[ "$before" == *"toolchain install stable"* && "$before" == *"libgtk-3-dev"* ]] ;;
      pacman) [[ "$before" == *" rust "* && "$before" == *"gtk3"* ]] ;;
    esac
    ensure_dependencies --deps-only
    [[ "$(< "$HOME/calls")" == "$before" ]]
    echo "$manager passed"
  )
done
mkdir -p "$root/old/bin" "$root/old/stable"
cat > "$root/old/bin/rustc" <<'EOF'
#!/bin/bash
echo 'rustc 1.87.0'
EOF
cat > "$root/old/bin/rustup" <<'EOF'
#!/bin/bash
set -eu
case "$1" in
  which)
    [[ -e "$HOME/stable/cargo" ]] || exit 1
    echo "$HOME/stable/cargo" ;;
  toolchain)
    [[ "$2 $3" == 'install stable' ]] || exit 1
    for name in cargo rustc; do ln -s "$tools/version" "$HOME/stable/$name"; done ;;
  *) exit 1 ;;
esac
EOF
chmod +x "$root/old/bin/"*
(
  export HOME="$root/old" tools="$root/tools"
  export PATH="$HOME/bin:$root/dnf/bin:$tools" CARGO_HOME="$HOME/.cargo"
  source "$repo/scripts/dependencies.sh"
  missing_dependencies
  [[ "${missing[*]}" == rust ]]
  ensure_dependencies --deps-only
  [[ "$(command -v cargo)" == "$HOME/stable/cargo" && ! -e "$HOME/calls" ]]
  echo 'Old Rust toolchain upgrade passed.'
)
mkdir -p "$root/failure/bin"
touch "$root/failure/fail"
if (
  export HOME="$root/failure" tools="$root/tools"
  export PATH="$HOME/bin:$tools" CARGO_HOME="$HOME/.cargo"
  bash -ec 'source "$1/scripts/dependencies.sh"; package_manager() { echo dnf; }; ensure_dependencies install' _ "$repo"
); then exit 1; else [[ $? == 42 ]]; fi
echo "Package failure propagated."
