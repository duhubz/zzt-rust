{
  lib,
  rustPlatform,
  fetchFromGitHub,
  pkg-config,
  alsa-lib,
  udev,
  libxkbcommon,
  wayland,
  libx11,
  libxcursor,
  libxi,
  libxrandr,
  nix-update-script,
}:

rustPlatform.buildRustPackage (finalAttrs: {
  pname = "zzt-rust";
  version = "1.0.1";

  __structuredAttrs = true;

  src = fetchFromGitHub {
    owner = "duhubz";
    repo = "zzt-rust";
    tag = "v${finalAttrs.version}";
    hash = "sha256-YndXVew9E6trNUnzID09BNAFsYxp3Rx2W4iMH42w0bg=";
  };

  cargoHash = "sha256-uJCGeOt8lriM2FE2+g3bXZGfJdbaZBUV8qqeosGGig0=";

  nativeBuildInputs = [
    pkg-config
  ];

  buildInputs = [
    alsa-lib
    udev
  ];

  postInstall = ''
    install -Dm644 assets/ZZT.DAT "$out/share/zzt-rust/ZZT.DAT"
    install -Dm644 reference/reconstruction-of-zzt/RES/DEMO.ZZT "$out/share/zzt-rust/DEMO.ZZT"
    install -Dm644 reference/reconstruction-of-zzt/DOC/*.HLP -t "$out/share/zzt-rust/"

    substituteInPlace packaging/linux/io.github.duhubz.zzt-rust.desktop \
      --replace-fail "/usr/share/zzt-rust" "$out/share/zzt-rust"
    install -Dm644 packaging/linux/io.github.duhubz.zzt-rust.desktop \
      "$out/share/applications/io.github.duhubz.zzt-rust.desktop"

    install -Dm644 packaging/linux/io.github.duhubz.zzt-rust.metainfo.xml \
      "$out/share/metainfo/io.github.duhubz.zzt-rust.metainfo.xml"
    install -Dm644 packaging/linux/io.github.duhubz.zzt-rust.svg \
      "$out/share/icons/hicolor/scalable/apps/io.github.duhubz.zzt-rust.svg"
    install -Dm644 packaging/linux/io.github.duhubz.zzt-rust.png \
      "$out/share/icons/hicolor/256x256/apps/io.github.duhubz.zzt-rust.png"
  '';

  postFixup = ''
    patchelf --add-rpath "${
      lib.makeLibraryPath [
        libxkbcommon
        wayland
        libx11
        libxcursor
        libxi
        libxrandr
      ]
    }" "$out/bin/zzt-rust"
  '';

  passthru.updateScript = nix-update-script { };

  meta = {
    description = "Cross-platform Rust port of Tim Sweeney's 1991 DOS game ZZT 3.2";
    homepage = "https://github.com/duhubz/zzt-rust";
    license = lib.licenses.mit;
    maintainers = with lib.maintainers; [ duhubz ];
    mainProgram = "zzt-rust";
    platforms = lib.platforms.linux;
  };
})
