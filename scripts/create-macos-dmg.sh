#!/bin/sh
# Build a polished, headless-safe macOS DMG installer with:
#   - MarkVerse.app + /Applications symlink
#   - High-DPI (Retina 1x+2x TIFF) Paper Light drag-to-Applications background
#   - Deterministic Finder .DS_Store icon view layout (no Finder AppleScript)
#   - Custom volume icon (.VolumeIcon.icns)
#
# Build only. Never launch MarkVerse.app or open Finder windows.
set -eu

script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo_dir=$(CDPATH= cd -- "$script_dir/.." && pwd)

usage() {
    printf 'Usage: %s <app-bundle> <output-dmg> [--volume-name <name>] [--icon <icns>] [--background-preview <png>]\n' "$0" >&2
    exit 2
}

if [ $# -lt 2 ]; then
    usage
fi

app_bundle=$1
output_dmg=$2
shift 2

volume_name=MarkVerse
icon_path=""
preview_png=""

while [ $# -gt 0 ]; do
    case "$1" in
        --volume-name)
            [ $# -ge 2 ] || usage
            volume_name=$2
            shift 2
            ;;
        --icon)
            [ $# -ge 2 ] || usage
            icon_path=$2
            shift 2
            ;;
        --background-preview)
            [ $# -ge 2 ] || usage
            preview_png=$2
            shift 2
            ;;
        *)
            printf 'Unknown option: %s\n' "$1" >&2
            usage
            ;;
    esac
done

if [ ! -d "$app_bundle" ]; then
    printf 'Error: App bundle not found: %s\n' "$app_bundle" >&2
    exit 1
fi

app_bundle=$(CDPATH= cd -- "$(dirname -- "$app_bundle")" && pwd)/$(basename -- "$app_bundle")
app_name=$(basename -- "$app_bundle")
out_dir=$(dirname -- "$output_dmg")
mkdir -p "$out_dir"
output_dmg=$(CDPATH= cd -- "$out_dir" && pwd)/$(basename -- "$output_dmg")

if [ -z "$icon_path" ] && [ -f "$app_bundle/Contents/Resources/MarkVerse.icns" ]; then
    icon_path="$app_bundle/Contents/Resources/MarkVerse.icns"
fi

# Window & icon geometry (logical points; shared between artwork and .DS_Store)
win_w=660
win_h=400
app_x=180
apps_x=480
icon_y=194
icon_size=128
text_size=13

tmp_dir=$(mktemp -d "${TMPDIR:-/tmp}/markverse-dmg.XXXXXX")
mnt_dir="$tmp_dir/mnt"
mounted=0

detach_volume() {
    if [ "$mounted" = 1 ] && [ -d "$mnt_dir" ]; then
        attempt=0
        while [ "$attempt" -lt 5 ]; do
            if hdiutil detach "$mnt_dir" >/dev/null 2>&1; then
                mounted=0
                return 0
            fi
            attempt=$((attempt + 1))
            sleep 1
        done
        hdiutil detach -force "$mnt_dir" >/dev/null 2>&1 || true
        mounted=0
    fi
}

cleanup() {
    detach_volume
    rm -rf "$tmp_dir"
}
trap cleanup EXIT INT TERM

# 1. Render Retina (1x + 2x) background artwork and pack into multi-resolution TIFF
bg_1x="$tmp_dir/background@1x.png"
bg_2x="$tmp_dir/background@2x.png"
bg_tiff="$tmp_dir/background.tiff"

if [ -n "$preview_png" ]; then
    swift "$script_dir/generate-dmg-background.swift" \
        --out-1x "$bg_1x" \
        --out-2x "$bg_2x" \
        --preview-out "$preview_png" \
        --app-icon "$repo_dir/resources/icon.png" \
        --width "$win_w" \
        --height "$win_h" \
        --app-x "$app_x" \
        --apps-x "$apps_x" \
        --icon-y "$icon_y" \
        --icon-size "$icon_size"
else
    swift "$script_dir/generate-dmg-background.swift" \
        --out-1x "$bg_1x" \
        --out-2x "$bg_2x" \
        --width "$win_w" \
        --height "$win_h" \
        --app-x "$app_x" \
        --apps-x "$apps_x" \
        --icon-y "$icon_y" \
        --icon-size "$icon_size"
fi

tiffutil -cathidpicheck "$bg_1x" "$bg_2x" -out "$bg_tiff" >/dev/null

# 2. Stage volume contents: MarkVerse.app, /Applications symlink, hidden background & icon
stage_dir="$tmp_dir/stage"
mkdir -p "$stage_dir/.background"
ditto "$app_bundle" "$stage_dir/$app_name"
ln -s /Applications "$stage_dir/Applications"
cp "$bg_tiff" "$stage_dir/.background/background.tiff"

if [ -n "$icon_path" ] && [ -f "$icon_path" ]; then
    cp "$icon_path" "$stage_dir/.VolumeIcon.icns"
fi

# Calculate HFS+ image size with generous headroom (minimum 48 MiB)
app_kb=$(du -sk "$stage_dir" | awk '{print $1}')
dmg_mb=$(( (app_kb / 1024) + 32 ))
if [ "$dmg_mb" -lt 48 ]; then
    dmg_mb=48
fi

# 3. Create read-write HFS+ disk image and mount privately without opening Finder
rw_dmg="$tmp_dir/rw.dmg"
hdiutil create \
    -fs HFS+ \
    -fsargs "-c c=64,a=16,e=16" \
    -volname "$volume_name" \
    -srcfolder "$stage_dir" \
    -size "${dmg_mb}m" \
    -ov \
    -format UDRW \
    "$rw_dmg" >/dev/null

mkdir -p "$mnt_dir"
hdiutil attach \
    -readwrite \
    -noverify \
    -noautoopen \
    -nobrowse \
    -mountpoint "$mnt_dir" \
    "$rw_dmg" >/dev/null
mounted=1

# 4. Suppress fsevents log bloat, hide support files, and flag custom volume icon
mkdir -p "$mnt_dir/.fseventsd"
touch "$mnt_dir/.fseventsd/no_log"
chflags hidden "$mnt_dir/.background" "$mnt_dir/.fseventsd" 2>/dev/null || true

if [ -f "$mnt_dir/.VolumeIcon.icns" ]; then
    chflags hidden "$mnt_dir/.VolumeIcon.icns" 2>/dev/null || true
    if ! command -v SetFile >/dev/null 2>&1 || ! SetFile -a C "$mnt_dir" 2>/dev/null; then
        if command -v xattr >/dev/null 2>&1; then
            # Set kHasCustomIcon (0x0400 at FinderInfo bytes 8..9) without requiring Carbon SetFile
            xattr -wx com.apple.FinderInfo \
                0000000000000000040000000000000000000000000000000000000000000000 \
                "$mnt_dir"
        fi
    fi
fi

# 5. Write deterministic Finder .DS_Store with live HFS+ CNIDs and Classic Alias v2
python3 "$script_dir/generate-dmg-dsstore.py" \
    --mount-point "$mnt_dir" \
    --volume-name "$volume_name" \
    --background ".background/background.tiff" \
    --window-width "$win_w" \
    --window-height "$win_h" \
    --icon-size "$icon_size" \
    --text-size "$text_size" \
    --item "$app_name:$app_x:$icon_y" \
    --item "Applications:$apps_x:$icon_y"

chmod 644 "$mnt_dir/.DS_Store"
sync
detach_volume

# 6. Compress to read-only UDZO DMG and verify integrity
rm -f "$output_dmg"
hdiutil convert "$rw_dmg" \
    -format UDZO \
    -imagekey zlib-level=9 \
    -ov \
    -o "$output_dmg" >/dev/null

hdiutil verify "$output_dmg" >/dev/null
printf 'Built DMG: %s\n' "$output_dmg"
