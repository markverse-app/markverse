#!/bin/sh
# Portable development bundle; no install or launch.
set -eu
repo_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$repo_dir"
profile=debug
case "${1:-}" in
    --release) profile=release; cargo build --locked --release --bin markverse ;;
    "") cargo build --locked --bin markverse ;;
    *) printf 'Use --release or no argument\n' >&2; exit 2 ;;
esac
bundle="$repo_dir/build/MarkVerse-linux"
mkdir -p "$bundle/licenses"
cp "target/$profile/markverse" "$bundle/markverse"
cp resources/icon.png "$bundle/markverse.png"
cp LICENSE NOTICE THIRD_PARTY.md THIRD_PARTY_NOTICES.md LICENSES/* "$bundle/licenses/"
cat > "$bundle/dev.markverse.app.desktop" <<'DESKTOP'
[Desktop Entry]
Name=MarkVerse
Comment=Write local Markdown documents
Exec=markverse %F
Icon=markverse
Type=Application
Terminal=false
Categories=Office;TextEditor;
MimeType=text/markdown;text/x-markdown;inode/directory;
StartupWMClass=dev.markverse.app
DESKTOP
printf 'Install the binary on PATH and desktop/icon assets using your desktop environment. This script does not install or launch.\n' > "$bundle/INSTALL.txt"
tar -czf "$repo_dir/build/MarkVerse-linux.tar.gz" -C "$repo_dir/build" MarkVerse-linux
printf 'Built: %s\n' "$bundle"
