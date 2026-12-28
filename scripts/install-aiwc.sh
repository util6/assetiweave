#!/bin/sh
# Standalone installer for AssetIWeave CLI (`aiwc`).
# Compatible with POSIX sh and macOS bash 3.2.

set -eu

DEFAULT_MANIFEST_URL="https://github.com/util6/assetiweave-releases/releases/latest/download/cli-manifest.json"
MANIFEST_URL="${ASSETIWEAVE_CLI_MANIFEST_URL:-$DEFAULT_MANIFEST_URL}"
INSTALL_DIR="${ASSETIWEAVE_INSTALL_DIR:-$HOME/.local/bin}"
NO_MODIFY_PATH="${ASSETIWEAVE_NO_MODIFY_PATH:-0}"
PATH_MARKER_BEGIN="# >>> AssetIWeave CLI PATH >>>"
PATH_MARKER_END="# <<< AssetIWeave CLI PATH <<<"

fail() {
  printf 'install-aiwc error: %s\n' "$1" >&2
  exit 1
}

detect_os_arch() {
  os_name="$(uname -s)"
  arch_name="$(uname -m)"
  case "$os_name/$arch_name" in
    Linux/x86_64|Linux/amd64)
      TARGET_TRIPLE="x86_64-unknown-linux-gnu"
      DEFAULT_HOME="${XDG_DATA_HOME:-$HOME/.local/share}/com.assetiweave.desktop"
      ;;
    Linux/aarch64|Linux/arm64)
      TARGET_TRIPLE="aarch64-unknown-linux-gnu"
      DEFAULT_HOME="${XDG_DATA_HOME:-$HOME/.local/share}/com.assetiweave.desktop"
      ;;
    Darwin/arm64|Darwin/aarch64)
      TARGET_TRIPLE="aarch64-apple-darwin"
      DEFAULT_HOME="$HOME/Library/Application Support/com.assetiweave.desktop"
      ;;
    Darwin/x86_64)
      TARGET_TRIPLE="x86_64-apple-darwin"
      DEFAULT_HOME="$HOME/Library/Application Support/com.assetiweave.desktop"
      ;;
    *)
      fail "unsupported platform: ${os_name}/${arch_name}"
      ;;
  esac
  APP_HOME="${ASSETIWEAVE_HOME:-$DEFAULT_HOME}"
}

download_file() {
  url="$1"
  dest="$2"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$url" -o "$dest"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$dest" "$url"
  else
    fail "either curl or wget is required to download aiwc"
  fi
}

compute_sha256() {
  file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file" | awk '{print tolower($1)}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$file" | awk '{print tolower($1)}'
  elif command -v openssl >/dev/null 2>&1; then
    openssl dgst -sha256 "$file" | awk '{print tolower($NF)}'
  else
    fail "sha256sum, shasum, or openssl is required to verify download integrity"
  fi
}

parse_manifest() {
  manifest_file="$1"
  target="$2"

  if command -v jq >/dev/null 2>&1; then
    MANIFEST_VERSION="$(jq -r '.version // empty' "$manifest_file")"
    ARTIFACT_URL="$(jq -r --arg t "$target" '.targets[$t].url // empty' "$manifest_file")"
    ARTIFACT_SHA="$(jq -r --arg t "$target" '.targets[$t].sha256 // empty' "$manifest_file" | tr 'A-F' 'a-f')"
    return 0
  fi

  if command -v python3 >/dev/null 2>&1; then
    parsed="$(python3 - "$manifest_file" "$target" <<'PY'
import json, sys
data = json.load(open(sys.argv[1], "r", encoding="utf-8"))
t = data.get("targets", {}).get(sys.argv[2], {})
print(data.get("version", ""))
print(t.get("url", ""))
print(str(t.get("sha256", "")).lower())
PY
)"
    MANIFEST_VERSION="$(printf '%s\n' "$parsed" | sed -n '1p')"
    ARTIFACT_URL="$(printf '%s\n' "$parsed" | sed -n '2p')"
    ARTIFACT_SHA="$(printf '%s\n' "$parsed" | sed -n '3p')"
    return 0
  fi

  if command -v node >/dev/null 2>&1; then
    parsed="$(node -e '
      const fs = require("fs");
      const data = JSON.parse(fs.readFileSync(process.argv[1], "utf8"));
      const t = (data.targets && data.targets[process.argv[2]]) || {};
      console.log(data.version || "");
      console.log(t.url || "");
      console.log(String(t.sha256 || "").toLowerCase());
    ' "$manifest_file" "$target")"
    MANIFEST_VERSION="$(printf '%s\n' "$parsed" | sed -n '1p')"
    ARTIFACT_URL="$(printf '%s\n' "$parsed" | sed -n '2p')"
    ARTIFACT_SHA="$(printf '%s\n' "$parsed" | sed -n '3p')"
    return 0
  fi

  # Pure POSIX awk fallback for minimal headless Linux containers.
  MANIFEST_VERSION="$(awk -F'"' '/"version"[[:space:]]*:/ { print $4; exit }' "$manifest_file")"
  block="$(awk -v tgt="\"$target\"" '
    $0 ~ tgt "[[:space:]]*:[[:space:]]*\\{" { in_tgt=1; next }
    in_tgt && /}/ { in_tgt=0 }
    in_tgt { print }
  ' "$manifest_file")"
  ARTIFACT_URL="$(printf '%s\n' "$block" | awk -F'"' '/"url"[[:space:]]*:/ { print $4; exit }')"
  ARTIFACT_SHA="$(printf '%s\n' "$block" | awk -F'"' '/"sha256"[[:space:]]*:/ { print tolower($4); exit }')"
}

validate_tar_archive() {
  archive="$1"
  listing="$(tar -tzf "$archive")" || fail "failed to inspect downloaded archive"
  found_aiwc=0
  old_ifs="$IFS"
  IFS='
'
  for entry in $listing; do
    case "$entry" in
      /*|*..*|*\\*)
        IFS="$old_ifs"
        fail "unsafe entry path in archive: $entry"
        ;;
      aiwc|./aiwc)
        found_aiwc=1
        ;;
    esac
  done
  IFS="$old_ifs"
  [ "$found_aiwc" -eq 1 ] || fail "archive does not contain expected 'aiwc' binary"

  verbose_listing="$(tar -tvzf "$archive")" || fail "failed to inspect tar entry types"
  if printf '%s\n' "$verbose_listing" | grep -qE '^[lh]'; then
    fail "archive contains disallowed symlink or hardlink entry"
  fi
}

json_escape() {
  printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'
}

write_metadata() {
  meta_path="$APP_HOME/cli-install-meta.json"
  mkdir -p "$APP_HOME"
  existing_once="false"
  if [ -f "$meta_path" ] && grep -q '"path_auto_configured_once"[[:space:]]*:[[:space:]]*true' "$meta_path"; then
    existing_once="true"
  fi
  if [ "$PATH_UPDATED_NOW" = "true" ]; then
    existing_once="true"
  fi
  now_utc="$(date -u +"%Y-%m-%dT%H:%M:%SZ")"
  esc_version="$(json_escape "$MANIFEST_VERSION")"
  esc_sha="$(json_escape "$BINARY_SHA")"
  esc_path="$(json_escape "$TARGET_BIN")"
  tmp_meta="$APP_HOME/.cli-install-meta.tmp.$$"
  cat > "$tmp_meta" <<EOF
{
  "schema_version": 1,
  "managed_by": "standalone",
  "installed_version": "$esc_version",
  "installed_sha256": "$esc_sha",
  "install_path": "$esc_path",
  "path_auto_configured_once": $existing_once,
  "updated_at": "$now_utc"
}
EOF
  mv -f "$tmp_meta" "$meta_path"
}

choose_rc_file() {
  case "${SHELL:-}" in
    *zsh*)
      printf '%s\n' "$HOME/.zshrc"
      ;;
    *bash*)
      if [ "$(uname -s)" = "Darwin" ] && [ -f "$HOME/.bash_profile" ]; then
        printf '%s\n' "$HOME/.bash_profile"
      else
        printf '%s\n' "$HOME/.bashrc"
      fi
      ;;
    *)
      printf '%s\n' "$HOME/.profile"
      ;;
  esac
}

configure_path_if_needed() {
  PATH_UPDATED_NOW="false"
  if [ "$NO_MODIFY_PATH" = "1" ]; then
    return 0
  fi
  case ":$PATH:" in
    *":$INSTALL_DIR:"*)
      return 0
      ;;
  esac
  rc_file="$(choose_rc_file)"
  mkdir -p "$(dirname "$rc_file")"
  if [ -f "$rc_file" ] && grep -F "$PATH_MARKER_BEGIN" "$rc_file" >/dev/null 2>&1; then
    return 0
  fi
  {
    printf '\n%s\n' "$PATH_MARKER_BEGIN"
    printf 'export PATH="%s:$PATH"\n' "$INSTALL_DIR"
    printf '%s\n' "$PATH_MARKER_END"
  } >> "$rc_file"
  PATH_UPDATED_NOW="true"
  printf 'Added %s to PATH in %s\n' "$INSTALL_DIR" "$rc_file"
}

main() {
  detect_os_arch
  TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/aiwc-install.XXXXXX")"
  trap 'rm -rf "$TMP_DIR"' EXIT INT TERM

  MANIFEST_FILE="$TMP_DIR/cli-manifest.json"
  download_file "$MANIFEST_URL" "$MANIFEST_FILE"
  parse_manifest "$MANIFEST_FILE" "$TARGET_TRIPLE"

  [ -n "$MANIFEST_VERSION" ] || fail "manifest missing version"
  [ -n "$ARTIFACT_URL" ] || fail "manifest missing url for target $TARGET_TRIPLE"
  [ -n "$ARTIFACT_SHA" ] || fail "manifest missing sha256 for target $TARGET_TRIPLE"
  case "$ARTIFACT_SHA" in
    *[!0-9a-f]*)
      fail "invalid sha256 in manifest: $ARTIFACT_SHA"
      ;;
  esac
  [ "${#ARTIFACT_SHA}" -eq 64 ] || fail "invalid sha256 length in manifest: $ARTIFACT_SHA"

  ARCHIVE_FILE="$TMP_DIR/aiwc.tar.gz"
  download_file "$ARTIFACT_URL" "$ARCHIVE_FILE"
  ACTUAL_SHA="$(compute_sha256 "$ARCHIVE_FILE")"
  if [ "$ACTUAL_SHA" != "$ARTIFACT_SHA" ]; then
    fail "SHA256 mismatch: expected $ARTIFACT_SHA, got $ACTUAL_SHA"
  fi

  validate_tar_archive "$ARCHIVE_FILE"
  EXTRACT_DIR="$TMP_DIR/extract"
  mkdir -p "$EXTRACT_DIR"
  tar -xzf "$ARCHIVE_FILE" -C "$EXTRACT_DIR"
  if [ -f "$EXTRACT_DIR/aiwc" ]; then
    EXTRACTED_BIN="$EXTRACT_DIR/aiwc"
  elif [ -f "$EXTRACT_DIR/./aiwc" ]; then
    EXTRACTED_BIN="$EXTRACT_DIR/./aiwc"
  else
    fail "extracted archive missing aiwc binary"
  fi

  mkdir -p "$INSTALL_DIR"
  STAGED_BIN="$INSTALL_DIR/.aiwc.tmp.$$"
  TARGET_BIN="$INSTALL_DIR/aiwc"
  cp "$EXTRACTED_BIN" "$STAGED_BIN"
  chmod 755 "$STAGED_BIN"
  mv -f "$STAGED_BIN" "$TARGET_BIN"
  ln -sf aiwc "$INSTALL_DIR/assetiweave-cli"

  BINARY_SHA="$(compute_sha256 "$TARGET_BIN")"
  configure_path_if_needed
  write_metadata

  printf 'Installed AssetIWeave CLI %s to %s\n' "$MANIFEST_VERSION" "$TARGET_BIN"
}

main "$@"
