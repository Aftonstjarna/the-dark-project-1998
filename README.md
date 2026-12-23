# The Dark Project 1998 (tdp_1998.kpf)

A standalone, pure-Rust GUI + CLI converter that packages your original 13-mission 1998 *Thief: The Dark Project* installation (stock or GOG/TFix-patched) into a self-contained `fms/tdp_1998.kpf` campaign archive for **Thief: The Dark Project Remastered**.

No retail game assets are bundled in this repository. Thief Gold installs (`miss15`–`miss17`) are rejected automatically because *Thief: The Dark Project Remastered* already ships Thief Gold natively.

---

## Features

- **Cross-Platform GUI & CLI (Windows + Linux)**:
  - Launch with no arguments for a native GUI with folder pickers, install auto-detection, progress bar, and live log.
  - Pass `--cli` / flags for headless builds or `.kpf` verification (`--verify-only`).
- **Original 1998 13-Mission Campaign**:
  - Imports `res/*.crf`, `miss1`–`miss7` and `miss9`–`miss14`, `dark.gam`, and `motiondb.bin`, along with original 1998 mission goals (`miss9`, `miss10`), books, textures, sounds, and models that differ from Thief Gold.
  - Configures `fm.cfg` with `mission_map 1 2 3 4 5 6 7 9 10 11 12 13 14` and ensures Mission 14 triggers the end credits (`miss_14` `credits` flag).
- **GOG & TFix Compatibility**:
  - Imports official campaign `.dml` patches (`miss*.mis.dml`, `dbmods/*.dml`, `osm/gamesys.dml`) and `patches/mesh.crf` (`armcn2.*` for Constantine's Sword).
  - Skips incompatible 32-bit binaries and legacy overlays (`*.osm`, `mods/gamepad/`, `patches/intrface.crf`, `osm/sq_scripts/victory.nut`, `FMdml/`).
  - Upgrades `+Receptron` / `+StimSource` to `++Receptron` / `++StimSource`, removes `#script "script-t1"` and `VictoryCheck_Script` blocks, and provides a 64-bit Squirrel `TransformLock` script (`sq_scripts/T1_Compat.nut`) for *The Haunted Cathedral* (`miss7`).
- **Smart Cutscene Conversion & Asset Unshadowing**:
  - By default, converts only the 5 original 1998 videos that differ from Thief Gold / Remastered (`b09.avi`, `b10.avi`, `credits.avi`, `death.avi`, `success.avi`) to VP9/Opus `.webm` via `ffmpeg` (with an optional static `ffmpeg` downloader), leaving Remastered's HD upscaled videos and subtitles active for the remaining 15 unchanged videos. Pass `--all-movies` (or enable it in Advanced options) to convert all 20 `.avi` files instead.
  - Converts any `.dds` textures to lossless RGBA8 `.png`.
  - Unshadows Remastered fonts, menus, UI strings, and book layouts (Tier 1), Remastered HD shared models (Tier 2), and strips authoring junk and exact `thief.kpf` / `mods/thiefee.kpf` duplicates (Tier 3) to keep `fms/tdp_1998.kpf` compact.

---

## Usage

### GUI Mode
Run the binary with no arguments:
```bash
./tdp-1998-converter
```
(Or double-click `tdp-1998-converter.exe` on Windows.)

### CLI Mode
```bash
# Auto-detect installs, download ffmpeg if missing, and build fms/tdp_1998.kpf:
./tdp-1998-converter --cli --download-ffmpeg

# Explicit paths:
./tdp-1998-converter --cli \
  --tdp "/path/to/Thief The Dark Project" \
  --remaster "/path/to/Thief The Dark Project Remastered" \
  --ffmpeg /usr/bin/ffmpeg

# Convert all 20 original AVI cutscenes instead of only the 5 OG-distinct videos:
./tdp-1998-converter --cli --all-movies

# Verify an existing tdp_1998.kpf:
./tdp-1998-converter --verify-only "/path/to/fms/tdp_1998.kpf"
```

### Options

| Flag | Default | Description |
|---|---|---|
| `--all-movies` | Off | Convert all 20 `.avi` cutscenes instead of only `b09`, `b10`, `credits`, `death`, `success`. |
| `--skip-movies` | Off | Skip `.avi` → `.webm` video conversion. |
| `--no-tfix` | Off | Skip GOG/TFix `patches/*.crf`, `dbmods/`, `osm/gamesys.dml`, and root `.dml` layers. |
| `--no-tier1` | Off | Keep 1998 fonts, menu PCX screens, UI strings, and `bookr.bin` layouts. |
| `--no-tier2` | Off | Keep 1998 shared meshes and `.bin` models where Remastered HD models exist. |
| `--no-tier3` | Off | Keep authoring junk and exact `thief.kpf` / `mods/thiefee.kpf` duplicates. |

---

## Building from Source

Requires Rust (`cargo` / `rustc`). Zero C `-dev` dependencies required:

```bash
cargo build --release
```

On Windows, cross-compilation from Linux is also supported via `cargo-xwin` or GitHub Actions ([`.github/workflows/release.yml`](.github/workflows/release.yml)).

---

## Changelog

### v1.0.0-beta.2
- Added automatic GOG *Thief: The Dark Project Remastered* install detection via Windows GOG registry keys (`1477689565`) and common Windows/Linux install paths.

### v1.0.0-beta.1 *(implemented, pending human playtesting)*
- Initial cross-platform Rust GUI + CLI release of **tdp-1998-converter** for Windows and Linux (`--cli`, `--verify-only`, `--all-movies`, `--skip-movies`, `--no-tfix`, `--no-tier1/2/3`, install auto-detection, and static `ffmpeg` download support).
- Original 1998 13-mission (`miss1`–`miss7`, `miss9`–`miss14`) asset pipeline with Thief Gold detection/rejection, GOG/TFix patch importing (`patches/mesh.crf`, `dbmods/*.dml`, `osm/gamesys.dml`, `miss*.mis.dml`), `++Receptron` / `++StimSource` upgrades, `VictoryCheck_Script` / `script-t1` cleanup, `T1_Compat.nut` (`TransformLock`), `.dds` → PNG conversion, VP9/Opus `.webm` conversion for OG-distinct cutscenes, campaign badge generation (`campaignimage.png`), and Remaster Tier 1–3 unshadowing.

---

## AI Notice

This project, its compatibility scripts, and its documentation were created with AI assistance; the maintainer reviews and playtests all output.

---

## Legal & Trademarks

- **Requires legitimately owned copies** of original *Thief: The Dark Project* (1998) and *Thief: The Dark Project Remastered*. Zero retail game assets (models, textures, audio, missions, strings, or movies) are bundled in this repository; all game data is sourced locally from the user's own installation.
- **Not affiliated with or endorsed by** Looking Glass Studios, Eidos, Square Enix, Embracer Group, Nightdive Studios, or Atari. All trademarks belong to their respective owners.
- **License**: Converter code and clean-room Squirrel compatibility scripts are licensed under the [MIT License](LICENSE). Optional `ffmpeg` downloads fetch official LGPL static builds (`BtbN/FFmpeg-Builds`).
