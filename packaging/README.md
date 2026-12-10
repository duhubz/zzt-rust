# Linux Distribution Packaging

This directory contains freedesktop desktop-integration metadata and packaging
recipes for distributing `zzt-rust` on Linux.

## Licensing note for distro packages

Distro packages (`deb`, AUR, Flathub, Nixpkgs) bundle only the **MIT-licensed**
runtime assets from *The Reconstruction of ZZT* (`DEMO.ZZT`, `ZZT.DAT`, and
`*.HLP`), omitting Epic MegaGames' shareware `TOWN.ZZT` / `TOWN.HI` so every
package satisfies strict free-software policies (DFSG, Fedora, Flathub). Users
can load `TOWN.ZZT` or any community world from the
[Museum of ZZT](https://museumofzzt.com/) via `zzt-rust <world.zzt>`.

Because packages omit `TOWN.ZZT`, a bare `zzt-rust` starts the bundled
`DEMO.ZZT`, and `ZZT.DAT` / `*.HLP` resolve from the install data directory
(`/usr/share/zzt-rust`, `/app/share/zzt-rust`, or the executable's own folder)
after the beside-world and working-directory locations. Local `zzt.cfg`,
`TOWN.ZZT`, and resource files keep precedence (ADR 0074).

## Layout

- `linux/io.github.duhubz.zzt-rust.desktop` — Freedesktop desktop entry
- `linux/io.github.duhubz.zzt-rust.metainfo.xml` — AppStream MetaInfo
  (validate with `appstreamcli validate --no-net packaging/linux/io.github.duhubz.zzt-rust.metainfo.xml`)
- `linux/io.github.duhubz.zzt-rust.{svg,png}` — ZZT Player Character icon
- `aur/PKGBUILD` — Arch User Repository recipe
- `flatpak/io.github.duhubz.zzt-rust.yml` — Flathub manifest template
- `nix/package.nix` — Nixpkgs `rustPlatform.buildRustPackage` recipe

## Debian / Ubuntu (`.deb`)

Tagged GitHub Releases automatically build and attach
`zzt-rust_<version>_amd64.deb` alongside the `.tar.gz` archive (see
`.github/workflows/release.yml`). Install locally with:

```sh
sudo apt install ./zzt-rust_<version>_amd64.deb
```

## Submitting to AUR

1. Create an AUR account and upload your SSH public key at <https://aur.archlinux.org/>.
2. Clone the empty package repo:
   `git clone ssh://aur@aur.archlinux.org/zzt-rust.git`
3. Copy `packaging/aur/PKGBUILD` into it, update `sha256sums` with `updpkgsums`,
   generate `.SRCINFO` with `makepkg --printsrcinfo > .SRCINFO`, test with
   `makepkg -si`, then commit and `git push`.

## Submitting to Flathub

1. Fork <https://github.com/flathub/flathub> and branch from `new-pr`.
2. Copy `packaging/flatpak/io.github.duhubz.zzt-rust.yml`, fill in the release
   tarball `sha256`, and generate `cargo-sources.json` using
   `flatpak-cargo-generator.py Cargo.lock -o cargo-sources.json` from
   [flatpak-builder-tools](https://github.com/flatpak/flatpak-builder-tools).
3. Test locally with `flatpak-builder --user --install --force-clean build-dir io.github.duhubz.zzt-rust.yml`.
4. Open a PR against `flathub/flathub` (`new-pr`).

## Submitting to Nixpkgs

1. Copy `packaging/nix/package.nix` into `pkgs/by-name/zz/zzt-rust/package.nix`
   in a `NixOS/nixpkgs` checkout.
2. Replace both `lib.fakeHash` placeholders with the hashes reported by
   `nix-build -A zzt-rust`.
3. Open a PR against `NixOS/nixpkgs`.
