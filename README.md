# Cave Story+ Steam achievements bridge for Apple Silicon

Run the Steam `legacy` build of Cave Story+ natively on Apple Silicon macOS with Steam overlay and real Steam achievements intact.

## Why

The macOS executable shipped by Steam for Cave Story+ is a 32-bit i386 binary from 2011. macOS 10.15+ and Rosetta 2 cannot run 32-bit apps, so pressing Play produces the "32-bit applications are no longer supported" dialog. The 2026 Steam update did not include a macOS build.

This project replaces the launcher with a native arm64 build of [doukutsu-rs](https://github.com/doukutsu-rs/doukutsu-rs) 1.0.0 while keeping the Steam `legacy` game data, and bridges the original TSC `<ACHxxxx>` achievement opcodes (plus weapon/item/equipment/date checks) to the Steamworks API. Steam's overlay injects into the arm64 process because the macOS Steam client and its `gameoverlayrenderer.dylib` are universal binaries.

## What is in this repository

- `src/steam_achievements.rs` - the bridge module (dlopen of Valve's `libsteam_api.dylib`, flat Steamworks API, ACH index table, state polling)
- `patch/doukutsu-rs-1.0.0-steam-achievements.patch` - 4 small hunks against doukutsu-rs 1.0.0 to wire the module in
- `scripts/install.sh` - deploy the built binary into the Steam game directory

No Valve binaries, Steamworks headers, or game data are redistributed here.

## Requirements

- Apple Silicon Mac with macOS 11+
- A Steam purchase of Cave Story+ (appid 200900), set to the `legacy` beta branch in Steam
- Rust toolchain and `cmake` (`brew install cmake`)

## Build

```sh
git clone https://github.com/doukutsu-rs/doukutsu-rs.git
cd doukutsu-rs
git checkout 1.0.0
cp /path/to/this-repo/src/steam_achievements.rs src/
git apply /path/to/this-repo/patch/doukutsu-rs-1.0.0-steam-achievements.patch
cargo build --release
```

## Install

```sh
./scripts/install.sh /path/to/doukutsu-rs/target/release/doukutsu-rs
```

Then launch Cave Story+ from Steam (not from Finder). `Shift+Tab` opens the Steam overlay.

## Notes

- Steam updates or "Verify integrity of game files" will restore the original 32-bit launcher; rerun `install.sh` afterwards.
- Do not switch off the `legacy` beta branch: the 2026 data layout is not supported by doukutsu-rs.
- The bridge unlocks achievements by their real Steam API names through `SteamAPI_InitSafe` / `SetAchievement` / `StoreStats`; `libsteam_api.dylib` is taken from the local Steam client at install time.
- Date-specific achievements follow the original game: April 29 and December 23-30.

## License

MIT for the code and patch in this repository. doukutsu-rs is copyright its contributors; `libsteam_api.dylib` and Cave Story+ are property of Valve and Nicalis respectively.
