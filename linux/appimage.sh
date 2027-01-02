#!/bin/sh
# Derlenmiş programı tek dosyalık bir AppImage'a çevirir:
#   linux/appimage.sh target/release/oyun-merkezi OyunMerkezi-x86_64.AppImage
# AppImage, açılışı yapan küçük bir program ile sıkıştırılmış bir klasörün uç uca
# eklenmiş hâlidir. Gerekenler: curl, mksquashfs (squashfs-tools).
set -eu

program=$1
cikti=$2
surum=20251108
ozet=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
adres=https://github.com/AppImage/type2-runtime/releases/download/$surum/runtime-x86_64

kaynak=$(cd "$(dirname "$0")" && pwd)
gecici=$(mktemp -d)
trap 'rm -rf "$gecici"' EXIT

curl -fsSL --retry 3 -o "$gecici/runtime" "$adres"
echo "$ozet  $gecici/runtime" | sha256sum -c -

klasor=$gecici/AppDir
mkdir -p "$klasor"
install -m 755 "$program" "$klasor/AppRun"
cp "$kaynak/oyunmerkezi.desktop" "$klasor/"
cp "$kaynak/../assets/icon.png" "$klasor/oyunmerkezi.png"
ln -s oyunmerkezi.png "$klasor/.DirIcon"

mksquashfs "$klasor" "$gecici/icerik" -root-owned -noappend -quiet -no-progress -comp zstd
cat "$gecici/runtime" "$gecici/icerik" > "$cikti"
chmod 755 "$cikti"
