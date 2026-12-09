# Screenshots

Rendered headlessly from the platform-independent browser renderer
(`BrowserPlayer` + `SoftwareRenderer` in `src/web.rs`), so they use the same
8×14 IBM EGA CP437 font, CGA/EGA palette, linear-light scaling, and CRT
scanlines as the native window and the WebAssembly player.

- `demo.gif` — title/monitor screen, then the player walking through *Town of
  ZZT* (640×480, 4:3, scanlines off).
- `title.png` — *Town of ZZT* title/monitor screen (1280×960, 4:3, light
  scanlines).
- `armory.png` — *The Armory* board.
- `cave.png` — *The Cave* board.
- `social-preview.png` — 1280×640 GitHub social preview (upload under
  **Settings → General → Social preview**; the REST API does not expose it).

To regenerate, drive `BrowserPlayer::from_world_bytes` with
`assets/TOWN.ZZT`, call `render_rgba(width, height)`, and convert the raw RGBA
pixels to PNG.
