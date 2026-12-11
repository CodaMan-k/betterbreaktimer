# BetterBreakTimer

A lightweight, native macOS rewrite in Rust (`objc2` + `AppKit` + `CoreGraphics`) of [tom-james-watson/breaktimer-app](https://github.com/tom-james-watson/breaktimer-app), without Electron or Node.js.

Repository: https://github.com/CodaMan-k/betterbreaktimer

## Why BetterBreakTimer?
- **Tiny footprint:** ~6.6 MB `.app` bundle (4.7 MB ARM64 Mach-O binary) vs. ~199 MB Electron `.dmg`.
- **Low memory:** ~11 MB physical memory footprint (`footprint`) in a single process when idle in the menu bar.
- **Minimal power & wakeups:** Event-driven GCD main-thread dispatch with a 1s coalesced idle timer (0.0% idle CPU / 0 idle wakeups).

## Features
- Native macOS menu bar status item (`LSUIElement`, no Dock icon) with Retina template icon and live countdown (`Time to next break` or `Time since last break`).
- Multi-monitor non-focus-stealing break notification banners (60s grace period + 60s countdown) and full-screen/backdrop break overlay cards.
- Two notification modes: **Popup break** and **Simple notification**.
- Smart Breaks: CoreGraphics idle detection (`CGEventSourceSecondsSinceLastEventType`) and screen-lock / system-sleep detection with optional auto-detected break notifications.
- Per-day Working Hours with multiple time ranges and "Apply to all".
- Snooze (configurable duration & limit) and Skip support, plus "Immediately start breaks" and "Allow ending break early".
- Embedded break sounds (`Gong`, `Blip`, `Bloop`, `Ping`, `Scifi`) with volume control and live preview.
- Custom Primary & Text colors with live preview and Backdrop opacity control.
- Start at login via `~/Library/LaunchAgents/com.breaktimer.rust.plist`.
- Single-instance CLI / Unix socket control.

## Building & Installing
```bash
cargo test
./scripts/bundle_macos.sh
cp -R dist/BreakTimer.app /Applications/
open /Applications/BreakTimer.app
```

## CLI Usage
```bash
/Applications/BreakTimer.app/Contents/MacOS/breaktimer              # Start or open Settings if already running
/Applications/BreakTimer.app/Contents/MacOS/breaktimer settings     # Open Settings window
/Applications/BreakTimer.app/Contents/MacOS/breaktimer enable       # Enable breaks
/Applications/BreakTimer.app/Contents/MacOS/breaktimer disable      # Disable breaks
/Applications/BreakTimer.app/Contents/MacOS/breaktimer start-break  # Start a break immediately
/Applications/BreakTimer.app/Contents/MacOS/breaktimer status       # Print scheduler status
/Applications/BreakTimer.app/Contents/MacOS/breaktimer quit         # Quit running instance
```

## License
Distributed under `GPL-3.0-or-later` (see [LICENSE.md](LICENSE.md)), preserving attribution to [tom-james-watson/breaktimer-app](https://github.com/tom-james-watson/breaktimer-app).
