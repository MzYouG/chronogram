#!/usr/bin/env bash
set -euo pipefail

REPO="MzYouG/chronogram"
VERSION="${CHRONOGRAM_VERSION:-v0.1}"
MODE="binary"
PREFIX_BIN="${HOME}/.local/bin"
PREFIX_APP="${HOME}/.local/share/applications"
PREFIX_ICON="${HOME}/.local/share/icons/hicolor/scalable/apps"

usage() {
  cat <<EOF
Chronogram Native Linux Installer

Usage:
  install.sh [OPTIONS]

Options:
  --version <TAG>   Release tag to install (default: ${VERSION})
  --appimage        Install the portable x86_64 AppImage instead of the native binary
  --from-source     Clone and compile Chronogram natively with Cargo
  --uninstall       Remove installed binary, desktop file, and icon
  -h, --help        Show this help message

Environment:
  GITHUB_TOKEN      Optional token for downloading from a private GitHub repository
  CHRONOGRAM_REPO   Override owner/repo (default: ${REPO})
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version)
      VERSION="${2:?missing value for --version}"
      shift 2
      ;;
    --appimage)
      MODE="appimage"
      shift
      ;;
    --from-source)
      MODE="source"
      shift
      ;;
    --uninstall)
      MODE="uninstall"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

REPO="${CHRONOGRAM_REPO:-$REPO}"

if [[ "$MODE" == "uninstall" ]]; then
  rm -f "${PREFIX_BIN}/chronogram" \
        "${PREFIX_APP}/chronogram.desktop" \
        "${PREFIX_ICON}/chronogram.svg"
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "${PREFIX_APP}" >/dev/null 2>&1 || true
  command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "${HOME}/.local/share/icons/hicolor" >/dev/null 2>&1 || true
  echo "Chronogram removed from ${PREFIX_BIN} and desktop entries."
  exit 0
fi

OS="$(uname -s)"
ARCH="$(uname -m)"
if [[ "$OS" != "Linux" || "$ARCH" != "x86_64" ]]; then
  echo "Unsupported platform: ${OS} ${ARCH}. Prebuilt packages target Linux x86_64 (try --from-source)." >&2
  exit 1
fi

for cmd in curl mktemp; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    echo "Missing required tool: $cmd" >&2
    exit 1
  fi
done

curl_auth=()
if [[ -n "${GITHUB_TOKEN:-}" ]]; then
  curl_auth=(-H "Authorization: Bearer ${GITHUB_TOKEN}")
fi

write_desktop_entry() {
  local exec_path="$1"
  mkdir -p "${PREFIX_APP}" "${PREFIX_ICON}"
  cat > "${PREFIX_APP}/chronogram.desktop" <<DESKTOP
[Desktop Entry]
Name=Chronogram
Comment=Fast Instagram archive viewer & Time Machine
Exec=${exec_path} %f
Icon=chronogram
Terminal=false
Type=Application
Categories=Graphics;Photography;Utility;
StartupNotify=true
DESKTOP
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "${PREFIX_APP}" >/dev/null 2>&1 || true
  command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "${HOME}/.local/share/icons/hicolor" >/dev/null 2>&1 || true
}

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

mkdir -p "${PREFIX_BIN}" "${PREFIX_ICON}"

if [[ "$MODE" == "source" ]]; then
  for req in git cargo pkg-config; do
    if ! command -v "$req" >/dev/null 2>&1; then
      echo "Missing required build tool: $req" >&2
      exit 1
    fi
  done
  CLONE_URL="https://github.com/${REPO}.git"
  echo "Cloning ${REPO} (${VERSION})..."
  git clone --depth 1 --branch "${VERSION}" "${CLONE_URL}" "${TMP}/src" || git clone --depth 1 "${CLONE_URL}" "${TMP}/src"
  echo "Building release binary..."
  (cd "${TMP}/src" && cargo build --release)
  install -m 755 "${TMP}/src/target/release/chronogram" "${PREFIX_BIN}/chronogram"
  install -m 644 "${TMP}/src/assets/chronogram.svg" "${PREFIX_ICON}/chronogram.svg"
  write_desktop_entry "${PREFIX_BIN}/chronogram"
  echo "Installed Chronogram to ${PREFIX_BIN}/chronogram (built from source)."
  exit 0
fi

BASE_URL="https://github.com/${REPO}/releases/download/${VERSION}"

download_asset() {
  local asset="$1"
  local dest="$2"
  if [[ -n "${GITHUB_TOKEN:-}" ]]; then
    local api_url="https://api.github.com/repos/${REPO}/releases/tags/${VERSION}"
    local asset_url
    asset_url="$(curl -fsSL "${curl_auth[@]}" -H "Accept: application/vnd.github+json" "$api_url" \
      | python3 -c "import sys,json; d=json.load(sys.stdin); print(next((a['url'] for a in d.get('assets',[]) if a['name']=='${asset}'), ''))")"
    if [[ -z "$asset_url" ]]; then
      echo "Release asset '${asset}' not found in ${REPO}@${VERSION}." >&2
      exit 1
    fi
    curl -fsSL "${curl_auth[@]}" -H "Accept: application/octet-stream" "$asset_url" -o "$dest"
  else
    curl -fsSL "${BASE_URL}/${asset}" -o "$dest"
  fi
}

verify_sha256() {
  local asset="$1"
  local file="$2"
  if download_asset "SHA256SUMS.txt" "${TMP}/SHA256SUMS.txt" 2>/dev/null; then
    local expected
    expected="$(grep "  ${asset}\$" "${TMP}/SHA256SUMS.txt" | awk '{print $1}' || true)"
    if [[ -n "$expected" ]] && command -v sha256sum >/dev/null 2>&1; then
      echo "${expected}  ${file}" | sha256sum -c -
    fi
  fi
}

if [[ "$MODE" == "appimage" ]]; then
  ASSET="chronogram-${VERSION}-x86_64.AppImage"
  echo "Downloading ${ASSET}..."
  download_asset "$ASSET" "${TMP}/${ASSET}"
  verify_sha256 "$ASSET" "${TMP}/${ASSET}"
  install -m 755 "${TMP}/${ASSET}" "${PREFIX_BIN}/chronogram"
  curl -fsSL "${curl_auth[@]}" "https://raw.githubusercontent.com/${REPO}/${VERSION}/assets/chronogram.svg" \
    -o "${PREFIX_ICON}/chronogram.svg" 2>/dev/null || true
  write_desktop_entry "${PREFIX_BIN}/chronogram"
  echo "Installed Chronogram AppImage to ${PREFIX_BIN}/chronogram."
else
  ASSET="chronogram-${VERSION}-linux-x86_64.tar.gz"
  echo "Downloading ${ASSET}..."
  download_asset "$ASSET" "${TMP}/${ASSET}"
  verify_sha256 "$ASSET" "${TMP}/${ASSET}"
  tar -xzf "${TMP}/${ASSET}" -C "${TMP}"
  install -m 755 "${TMP}/chronogram" "${PREFIX_BIN}/chronogram"
  if [[ -f "${TMP}/chronogram.svg" ]]; then
    install -m 644 "${TMP}/chronogram.svg" "${PREFIX_ICON}/chronogram.svg"
  fi
  write_desktop_entry "${PREFIX_BIN}/chronogram"
  if command -v ldd >/dev/null 2>&1 && ldd "${PREFIX_BIN}/chronogram" 2>/dev/null | grep -q "not found"; then
    echo "Warning: some runtime libraries are missing:" >&2
    ldd "${PREFIX_BIN}/chronogram" | grep "not found" >&2 || true
    cat >&2 <<'DEPS'
Install GTK4, libadwaita, and GStreamer runtime packages:
  Arch:          sudo pacman -S gtk4 libadwaita gstreamer gst-plugins-base gst-plugins-good gst-plugins-bad gst-libav
  Ubuntu/Debian: sudo apt install libgtk-4-1 libadwaita-1-0 gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav
  Fedora:        sudo dnf install gtk4 libadwaita gstreamer1-plugins-base gstreamer1-plugins-good gstreamer1-plugins-bad-free
Or run this installer with --appimage for a self-contained bundle.
DEPS
  fi
  echo "Installed Chronogram to ${PREFIX_BIN}/chronogram."
fi

case ":${PATH}:" in
  *":${PREFIX_BIN}:"*) ;;
  *) echo "Note: add ${PREFIX_BIN} to your PATH (e.g. export PATH=\"\$HOME/.local/bin:\$PATH\")." ;;
esac
echo "Done! Launch with: chronogram"
