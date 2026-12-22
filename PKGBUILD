pkgname=sec-notes
pkgver=1.2.0
pkgrel=1
pkgdesc='Notas adesivas criptografadas para Omarchy'
arch=('x86_64')
url='https://github.com/jean00-bit/sec-notes'
depends=('gtk3' 'webkit2gtk-4.1' 'libappindicator' 'hicolor-icon-theme')
makedepends=('rust' 'imagemagick')
options=('!debug')

build() {
    cd "$startdir"
    cargo build --release --locked --bin sec-notes --features tauri/custom-protocol
}

check() {
    cd "$startdir"
    cargo test --release --locked --lib --features tauri/custom-protocol
}

package() {
    cd "$startdir"
    install -Dm755 "${CARGO_TARGET_DIR:-target}/release/sec-notes" "$pkgdir/usr/bin/sec-notes"
    install -Dm644 packaging/sec-notes.desktop "$pkgdir/usr/share/applications/sec-notes.desktop"
    install -Dm644 packaging/hyprland.lua "$pkgdir/usr/share/doc/sec-notes/hyprland.lua"
    install -Dm644 README.md "$pkgdir/usr/share/doc/sec-notes/README.md"

    local icon_root="$pkgdir/usr/share/icons/hicolor"
    local size directory
    for size in 16 32 48 64 128 256 512; do
        directory="$icon_root/${size}x${size}/apps"
        install -d "$directory"
        magick packaging/icon.png -resize "${size}x${size}" -strip "PNG32:$directory/sec-notes.png"
    done

    install -d "$icon_root/scalable/apps"
    {
        printf '<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="512" height="512" viewBox="0 0 512 512">'
        printf '<image width="512" height="512" xlink:href="data:image/png;base64,'
        base64 -w0 "$icon_root/512x512/apps/sec-notes.png"
        printf '"/></svg>\n'
    } > "$icon_root/scalable/apps/sec-notes.svg"
}
