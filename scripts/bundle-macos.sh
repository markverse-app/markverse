#!/bin/sh
# Build only. Never launch or register the application on the host.
set -eu
repo_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
preview=0
profile=debug
build_dmg=1
skip_build=0
target_triple=""
version_override=${MARKVERSE_VERSION:-}

while [ $# -gt 0 ]; do
    case "$1" in
        --preview) preview=1; shift ;;
        --release) profile=release; shift ;;
        --dmg) build_dmg=1; shift ;;
        --no-dmg) build_dmg=0; shift ;;
        --skip-build) skip_build=1; shift ;;
        --target)
            if [ $# -lt 2 ]; then
                printf 'Missing value for --target\n' >&2
                exit 2
            fi
            target_triple=$2
            shift 2
            ;;
        --version)
            if [ $# -lt 2 ]; then
                printf 'Missing value for --version\n' >&2
                exit 2
            fi
            version_override=$2
            shift 2
            ;;
        *) printf 'Unknown option: %s\n' "$1" >&2; exit 2 ;;
    esac
done

cd "$repo_dir"

extract_cargo_version() {
    awk '
        /^\[package\]/ { in_pkg=1; next }
        /^\[/ { in_pkg=0 }
        in_pkg && /^[[:space:]]*version[[:space:]]*=/ {
            gsub(/^[^"]*"/, "")
            gsub(/".*$/, "")
            print
            exit
        }
    ' "$repo_dir/Cargo.toml"
}

app_version=$version_override
if [ -z "$app_version" ]; then
    app_version=$(extract_cargo_version)
fi
app_version=${app_version#v}
if [ -z "$app_version" ]; then
    app_version=0.1.0
fi

export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-13.0}"

target_dir="$repo_dir/target/$profile"
if [ -n "$target_triple" ]; then
    target_dir="$repo_dir/target/$target_triple/$profile"
fi

if [ "$skip_build" = 0 ]; then
    if [ -n "$target_triple" ]; then
        if [ "$profile" = release ]; then
            cargo build --locked --release --target "$target_triple" --bin markverse
        else
            cargo build --locked --target "$target_triple" --bin markverse
        fi
    elif [ "$profile" = release ]; then
        cargo build --locked --release --bin markverse
    else
        cargo build --locked --bin markverse
    fi
fi

binary_path="$target_dir/markverse"
if [ ! -f "$binary_path" ]; then
    printf 'Error: Binary not found at %s (omit --skip-build to compile it)\n' "$binary_path" >&2
    exit 1
fi

if [ -n "$target_triple" ] && command -v lipo >/dev/null 2>&1; then
    expected_arch=""
    case "$target_triple" in
        x86_64-apple-darwin) expected_arch="x86_64" ;;
        aarch64-apple-darwin) expected_arch="arm64" ;;
    esac
    if [ -n "$expected_arch" ]; then
        actual_archs=$(lipo -archs "$binary_path" 2>/dev/null || true)
        case " $actual_archs " in
            *" $expected_arch "*) ;;
            *)
                printf 'Error: Expected Mach-O arch %s for %s, got: %s\n' "$expected_arch" "$binary_path" "$actual_archs" >&2
                exit 1
                ;;
        esac
    fi
fi

name=MarkVerse
identifier=dev.markverse.app
launcher=markverse
if [ "$preview" = 1 ]; then
    name="MarkVerse GPUI Preview"
    identifier=dev.markverse.writing-preview
fi

bundle="$repo_dir/build/$name.app"
rm -rf "$bundle"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources/Licenses"
cp resources/icon.png "$bundle/Contents/Resources/icon.png"
cp LICENSE THIRD_PARTY.md THIRD_PARTY_NOTICES.md NOTICE "$bundle/Contents/Resources/Licenses/"
cp LICENSES/* "$bundle/Contents/Resources/Licenses/"

if [ "$preview" = 1 ]; then
    cp "$binary_path" "$bundle/Contents/MacOS/markverse-bin"
    cat > "$bundle/Contents/MacOS/$launcher" <<'LAUNCHER'
#!/bin/sh
bundle_bin=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec "$bundle_bin/markverse-bin" --preview
LAUNCHER
    chmod +x "$bundle/Contents/MacOS/$launcher"
else
    # Use the native Mach-O binary directly as CFBundleExecutable so Launch Services,
    # Finder "Open With" / double-click Apple Events, and Dock identity work reliably.
    cp "$binary_path" "$bundle/Contents/MacOS/$launcher"
    chmod +x "$bundle/Contents/MacOS/$launcher"
fi

tmp_icon_dir=""
cleanup_tmp() {
    if [ -n "$tmp_icon_dir" ] && [ -d "$tmp_icon_dir" ]; then
        rm -rf "$tmp_icon_dir"
    fi
}
trap cleanup_tmp EXIT INT TERM

icon=icon.png
if command -v iconutil >/dev/null 2>&1 && command -v sips >/dev/null 2>&1; then
    tmp_icon_dir=$(mktemp -d "${TMPDIR:-/tmp}/markverse-icon.XXXXXX")
    iconset="$tmp_icon_dir/MarkVerse.iconset"
    mkdir -p "$iconset"
    for size in 16 32 128 256 512; do
        sips -z "$size" "$size" resources/icon.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
        doubled=$((size * 2))
        sips -z "$doubled" "$doubled" resources/icon.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
    done
    iconutil -c icns "$iconset" -o "$bundle/Contents/Resources/MarkVerse.icns"
    icon=MarkVerse.icns
fi

cat > "$bundle/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>$identifier</string>
<key>CFBundleName</key><string>$name</string>
<key>CFBundleDisplayName</key><string>$name</string>
<key>CFBundleExecutable</key><string>$launcher</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$app_version</string>
<key>CFBundleVersion</key><string>$app_version</string>
<key>NSMicrophoneUsageDescription</key><string>MarkVerse uses the microphone for optional voice dictation in the AI assistant.</string>
<key>NSSpeechRecognitionUsageDescription</key><string>MarkVerse uses on-device speech recognition for optional voice input in the AI assistant.</string>
<key>CFBundleIconFile</key><string>$icon</string>
<key>NSHighResolutionCapable</key><true/>
<key>LSMinimumSystemVersion</key><string>13.0</string>
PLIST
if [ "$preview" = 0 ]; then
    cat >> "$bundle/Contents/Info.plist" <<PLIST
<key>CFBundleDocumentTypes</key><array><dict>
<key>CFBundleTypeName</key><string>Markdown Document</string>
<key>CFBundleTypeRole</key><string>Editor</string>
<key>LSHandlerRank</key><string>Alternate</string>
<key>CFBundleTypeIconFile</key><string>$icon</string>
<key>LSItemContentTypes</key><array><string>net.daringfireball.markdown</string></array>
<key>CFBundleTypeExtensions</key><array><string>md</string><string>markdown</string><string>mdown</string><string>mkd</string><string>mdx</string></array>
</dict><dict>
<key>CFBundleTypeName</key><string>Folder</string>
<key>CFBundleTypeRole</key><string>Viewer</string>
<key>LSHandlerRank</key><string>Alternate</string>
<key>LSItemContentTypes</key><array><string>public.folder</string></array>
</dict></array>
<key>UTImportedTypeDeclarations</key><array><dict>
<key>UTTypeIdentifier</key><string>net.daringfireball.markdown</string>
<key>UTTypeDescription</key><string>Markdown Document</string>
<key>UTTypeConformsTo</key><array><string>public.plain-text</string></array>
<key>UTTypeTagSpecification</key><dict>
<key>public.filename-extension</key><array><string>md</string><string>markdown</string><string>mdown</string><string>mkd</string><string>mdx</string></array>
<key>public.mime-type</key><string>text/markdown</string>
</dict></dict></array>
PLIST
fi
printf '</dict></plist>\n' >> "$bundle/Contents/Info.plist"
plutil -lint "$bundle/Contents/Info.plist"

appex="$bundle/Contents/PlugIns/MarkVerseQuickLook.appex"
if [ "$preview" = 0 ] && command -v swiftc >/dev/null 2>&1; then
    ql_lib="$target_dir/libmarkverse_macos_quicklook.a"
    if [ "$skip_build" = 0 ] || [ ! -f "$ql_lib" ]; then
        if [ -n "$target_triple" ]; then
            if [ "$profile" = release ]; then
                cargo build --locked --release --target "$target_triple" -p markverse-macos-quicklook
            else
                cargo build --locked --target "$target_triple" -p markverse-macos-quicklook
            fi
        elif [ "$profile" = release ]; then
            cargo build --locked --release -p markverse-macos-quicklook
        else
            cargo build --locked -p markverse-macos-quicklook
        fi
    fi
    if [ ! -f "$ql_lib" ]; then
        printf 'Error: Quick Look static library not found at %s\n' "$ql_lib" >&2
        exit 1
    fi

    mkdir -p "$appex/Contents/MacOS" "$appex/Contents/Resources"
    sed \
        -e "s|@BUNDLE_ID@|$identifier.quicklook|g" \
        -e "s|@APP_VERSION@|$app_version|g" \
        "$repo_dir/macos/QuickLookExtension/Info.plist.in" > "$appex/Contents/Info.plist"
    plutil -lint "$appex/Contents/Info.plist"

    swift_opt="-Onone"
    if [ "$profile" = release ]; then
        swift_opt="-O"
    fi
    swift_target=""
    case "$target_triple" in
        x86_64-apple-darwin) swift_target="x86_64-apple-macos${MACOSX_DEPLOYMENT_TARGET}" ;;
        aarch64-apple-darwin) swift_target="arm64-apple-macos${MACOSX_DEPLOYMENT_TARGET}" ;;
    esac
    if [ -n "$swift_target" ]; then
        swiftc \
            -target "$swift_target" \
            "$swift_opt" \
            -parse-as-library \
            -application-extension \
            -import-objc-header "$repo_dir/macos/QuickLookExtension/MarkVerseQuickLook.h" \
            "$repo_dir/macos/QuickLookExtension/PreviewProvider.swift" \
            -L "$target_dir" \
            -lmarkverse_macos_quicklook \
            -framework Foundation \
            -framework Quartz \
            -framework UniformTypeIdentifiers \
            -Xlinker -e -Xlinker _NSExtensionMain \
            -o "$appex/Contents/MacOS/MarkVerseQuickLook"
    else
        swiftc \
            "$swift_opt" \
            -parse-as-library \
            -application-extension \
            -import-objc-header "$repo_dir/macos/QuickLookExtension/MarkVerseQuickLook.h" \
            "$repo_dir/macos/QuickLookExtension/PreviewProvider.swift" \
            -L "$target_dir" \
            -lmarkverse_macos_quicklook \
            -framework Foundation \
            -framework Quartz \
            -framework UniformTypeIdentifiers \
            -Xlinker -e -Xlinker _NSExtensionMain \
            -o "$appex/Contents/MacOS/MarkVerseQuickLook"
    fi
    chmod +x "$appex/Contents/MacOS/MarkVerseQuickLook"
fi

if command -v codesign >/dev/null 2>&1; then
    if [ -d "$appex" ]; then
        codesign --force --sign - \
            --entitlements "$repo_dir/macos/QuickLookExtension/MarkVerseQuickLook.entitlements" \
            "$appex"
        codesign --verify --strict "$appex"
    fi
    codesign --force --sign - "$bundle"
fi

if [ "$preview" = 0 ]; then
    # Keep MarkVerse.app directly at archive root for in-place macOS updates (src/updater.rs).
    rm -f "$repo_dir/build/MarkVerse-macos.zip"
    ditto -c -k --sequesterRsrc --keepParent "$bundle" "$repo_dir/build/MarkVerse-macos.zip"
    if [ "$build_dmg" = 1 ]; then
        sh "$repo_dir/scripts/create-macos-dmg.sh" "$bundle" "$repo_dir/build/MarkVerse-macos.dmg"
    fi
fi

printf 'Built: %s (version %s)\n' "$bundle" "$app_version"
