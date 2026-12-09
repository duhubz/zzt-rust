{
  lib,
  rustPlatform,
  fetchFromGitHub,
  pkg-config,
  alsa-lib,
  udev,
  libxkbcommon,
  wayland,
  xorg,
}:

rustPlatform.buildRustPackage rec {
  pname = "zzt-rust";
  version = "1.0.1";

  src = fetchFromGitHub {
    owner = "duhubz";
    repo = "zzt-rust";
    tag = "v${version}";
    hash = lib.fakeHash;
  };

  cargoHash = lib.fakeHash;

  nativeBuildInputs = [
    pkg-config
  ];

  buildInputs = [
    alsa-lib
    udev
    libxkbcommon
    wayland
    xorg.libX11
    xorg.libXcursor
    xorg.libXi
    xorg.libXrandr
  ];

  postInstall = ''
    install -Dm644 assets/ZZT.DAT "$out/share/zzt-rust/ZZT.DAT"
    install -Dm644 reference/reconstruction-of-zzt/RES/DEMO.ZZT "$out/share/zzt-rust/DEMO.ZZT"
    install -Dm644 reference/reconstruction-of-zzt/DOC/*.HLP -t "$out/share/zzt-rust/"

    substitute packaging/linux/io.github.duhubz.zzt-rust.desktop \
      "$out/share/applications/io.github.duhubz.zzt-rust.desktop" \
      --replace-fail "/usr/share/zzt-rust" "$out/share/zzt-rust"

    install -Dm644 packaging/linux/io.github.duhubz.zzt-rust.metainfo.xml \
      "$out/share/metainfo/io.github.duhubz.zzt-rust.metainfo.xml"
    install -Dm644 packaging/linux/io.github.duhubz.zzt-rust.svg \
      "$out/share/icons/hicolor/scalable/apps/io.github.duhubz.zzt-rust.svg"
    install -Dm644 packaging/linux/io.github.duhubz.zzt-rust.png \
      "$out/share/icons/hicolor/256x256/apps/io.github.duhubz.zzt-rust.png"
  '';

  meta = {
    description = "Cross-platform Rust port of Tim Sweeney's 1991 DOS game ZZT 3.2";
    homepage = "https://github.com/duhubz/zzt-rust";
    license = lib.licenses.mit;
    mainProgram = "zzt-rust";
    platforms = lib.platforms.linux;
  };
}
