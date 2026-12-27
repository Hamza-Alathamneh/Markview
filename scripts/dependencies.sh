# Shared by the source launcher and installer. Only install.sh requests changes.
cargo_bin="${CARGO_HOME:-$HOME/.cargo}/bin"
if [[ -d "$cargo_bin" ]]; then export PATH="$PATH:$cargo_bin"; fi

rust_ready() {
  local tool version
  for tool in rustc cargo; do
    version="$(RUSTUP_AUTO_INSTALL=0 "$tool" --version 2>/dev/null)" || return 1
    [[ "$version" =~ ^[^[:space:]]+[[:space:]]+([0-9]+)\.([0-9]+)\. ]] || return 1
    (( BASH_REMATCH[1] > 1 || (BASH_REMATCH[1] == 1 && BASH_REMATCH[2] >= 88) )) || return 1
  done
}

# Prefer the user's active toolchain. A separate stable toolchain can be used
# for this build without changing their default or editing shell profiles.
select_rust() {
  rust_ready && return 0
  if [[ -x /usr/bin/rustc && -x /usr/bin/cargo && ":$PATH:" == *:/usr/bin:* ]] &&
     PATH="/usr/bin:$PATH" rust_ready; then
    export PATH="/usr/bin:$PATH"
    return 0
  fi
  if command -v rustup >/dev/null && rustup which --toolchain stable cargo >/dev/null 2>&1; then
    local stable_bin
    stable_bin="$(dirname "$(rustup which --toolchain stable cargo)")"
    if PATH="$stable_bin:$PATH" rust_ready; then
      export PATH="$stable_bin:$PATH" RUSTUP_TOOLCHAIN=stable
      return 0
    fi
  fi
  return 1
}

missing_dependencies() {
  missing=()
  command -v cc >/dev/null && command -v ld >/dev/null || missing+=(compiler)
  if ! pkg-config --exists 'gtk+-3.0 >= 3.22' gdk-x11-3.0 gdk-wayland-3.0 \
      'webkit2gtk-4.1 >= 2.40' javascriptcoregtk-4.1 libsoup-3.0 2>/dev/null; then
    missing+=(webkit)
  fi
  node -e 'process.exit(Number(process.versions.node.split(".")[0]) >= 18 ? 0 : 1)' \
    2>/dev/null || missing+=(nodejs)
  command -v fc-list >/dev/null || missing+=(fontconfig)
  command -v xdg-open >/dev/null || missing+=(xdg-utils)
  command -v xdg-user-dir >/dev/null || missing+=(xdg-user-dirs)
  command -v update-desktop-database >/dev/null || missing+=(desktop-file-utils)
  select_rust || missing+=(rust)
}

package_manager() {
  local ID='' ID_LIKE='' family
  if [[ -r /etc/os-release ]]; then source /etc/os-release; fi
  for family in "$ID" $ID_LIKE; do
    case "$family" in
      fedora) echo dnf; return ;;
      debian|ubuntu) echo apt-get; return ;;
      arch) echo pacman; return ;;
    esac
  done
  echo unsupported
}

install_packages() {
  local manager="$1" item
  shift
  local -a packages=() admin=()
  for item in "$@"; do
    case "$manager:$item" in
      dnf:compiler) packages+=(gcc glibc-devel binutils) ;;
      dnf:webkit) packages+=(pkgconf-pkg-config gtk3-devel webkit2gtk4.1-devel libsoup3-devel) ;;
      dnf:rust) packages+=(rust cargo) ;;
      apt-get:compiler) packages+=(build-essential) ;;
      apt-get:webkit) packages+=(pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev) ;;
      apt-get:rust) packages+=(curl) ;; # Use rustup where distro Rust can predate Cargo.lock.
      pacman:compiler) packages+=(gcc binutils) ;;
      pacman:webkit) packages+=(pkgconf gtk3 webkit2gtk-4.1 libsoup3) ;;
      *) packages+=("$item") ;;
    esac
  done
  if [[ "$manager" == unsupported || -e /run/ostree-booted ]] || ! command -v "$manager" >/dev/null; then
    echo "Automatic system packages require Fedora (DNF), Debian/Ubuntu (APT) or Arch (pacman) on a writable system." >&2
    return 1
  fi
  if (( EUID != 0 )); then
    if command -v sudo >/dev/null; then admin=(sudo)
    elif command -v doas >/dev/null; then admin=(doas)
    else echo "Install sudo or doas to allow system package installation." >&2; return 1
    fi
  fi
  packages+=(ca-certificates)
  echo "Installing with $manager: ${packages[*]}"
  case "$manager" in
    dnf) "${admin[@]}" dnf install -y "${packages[@]}" ;;
    apt-get)
      "${admin[@]}" apt-get update
      "${admin[@]}" apt-get install -y "${packages[@]}" ;;
    pacman) "${admin[@]}" pacman -S --needed --noconfirm "${packages[@]}" ;;
  esac
  hash -r
}

install_rust() {
  local manager="$1"
  if ! command -v rustup >/dev/null; then
    command -v curl >/dev/null || install_packages "$manager" curl
    echo "Installing rustup for the current user from https://sh.rustup.rs"
    (
      bootstrap="$(mktemp)"
      trap 'rm -f -- "$bootstrap"' EXIT
      curl --proto '=https' --tlsv1.2 --fail --silent --show-error \
        https://sh.rustup.rs -o "$bootstrap"
      sh "$bootstrap" -y --no-modify-path --profile minimal --default-toolchain none
    )
    export PATH="$cargo_bin:$PATH"
  fi
  rustup toolchain install stable --profile minimal --no-self-update
}

ensure_dependencies() {
  local mode="$1" manager item
  local -a missing packages=()
  missing_dependencies
  if (( ${#missing[@]} == 0 )); then
    echo "Markview dependencies are ready."
    return
  fi
  echo "Missing or outdated dependencies: ${missing[*]}" >&2
  if [[ "$mode" == --check ]]; then
    echo 'Run ./install.sh --deps-only to install missing tools.' >&2
    return 1
  fi

  manager="$(package_manager)"
  for item in "${missing[@]}"; do
    if [[ "$item" == rust ]] && command -v rustup >/dev/null; then continue; fi
    packages+=("$item")
  done
  if (( ${#packages[@]} )); then install_packages "$manager" "${packages[@]}"; fi
  if ! select_rust; then install_rust "$manager"; fi
  missing_dependencies
  if (( ${#missing[@]} )); then
    echo "Still missing or outdated: ${missing[*]}. Check PATH and package versions." >&2
    return 1
  fi
}
