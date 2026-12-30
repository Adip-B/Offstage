#!/bin/bash
# Signs Offstage.app with your own free certificate, creating it on the first run.
#
# macOS remembers the App Management permission by who signed the app. Without a certificate
# every build counts as a new app and has to be allowed again; with one, you allow it once.
#
# Usage: scripts/sign.sh [path/to/Offstage.app]
set -euo pipefail

identity="Offstage Local Signing"
app="${1:-$(dirname "$0")/../src-tauri/target/release/bundle/macos/Offstage.app}"

if [[ ! -d "$app" ]]; then
  echo "No app at $app. Run 'cargo tauri build' first." >&2
  exit 1
fi

if ! security find-certificate -c "$identity" >/dev/null 2>&1; then
  echo "Creating the certificate '$identity' in your login keychain."
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' EXIT
  # The system's own openssl, because Homebrew's writes a format Keychain can't import.
  /usr/bin/openssl req -x509 -newkey rsa:2048 -sha256 -days 3650 -nodes \
    -subj "/CN=$identity" \
    -addext "basicConstraints=critical,CA:false" \
    -addext "keyUsage=critical,digitalSignature" \
    -addext "extendedKeyUsage=critical,codeSigning" \
    -keyout "$work/key.pem" -out "$work/cert.pem" 2>/dev/null
  /usr/bin/openssl pkcs12 -export -name "$identity" -passout pass:offstage \
    -inkey "$work/key.pem" -in "$work/cert.pem" -out "$work/identity.p12"
  security import "$work/identity.p12" -P offstage -T /usr/bin/codesign >/dev/null
fi

echo "Signing $app"
echo "If macOS asks to use the key '$identity', choose Always Allow."
codesign --force --sign "$identity" "$app"
codesign --verify --strict "$app"
echo "Done."
