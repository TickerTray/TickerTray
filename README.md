# ETF tracker

A TradingView-grade ETF chart desk in the tray of Windows, macOS and Linux: a small always-visible widget with live mini charts of every tracked ETF, a full chart desk where all charts zoom, scroll and switch timeframe together (or each alone), indicators, and buy-opportunity alarms on the desktop and the phone. kitdesign system, Tauri 2 shell.

- Plan: [docs/vision-and-plan.md](docs/vision-and-plan.md)
- Requirements: [docs/prd.md](docs/prd.md)
- Owner corrections to keep: [tasks/lessons.md](tasks/lessons.md)

## Use

- **Tray icon**: left click shows or hides the widget; right click: open the chart desk, pin on top, refresh, pause alarms, settings, quit. A yellow dot on the icon means an unread alarm.
- **Widget**: candle size in the header, pin, open desk, hide. Drag the header to move it. Click an ETF name to open its chart in the desk.
- **Chart desk**: candle size and range (1D to 5Y) steer each other; Indicators dropdown; chain icon per chart to unlink or relink; the wheel zooms, drag pans. Settings sidebar top left: refresh, instruments (add by search, reorder by drag, price alarm per ETF), alarms, ntfy push, data source, candle store, autostart.

Settings: `%APPDATA%\etf-tracker\settings.json` (macOS `~/Library/Application Support/etf-tracker`, Linux `~/.config/etf-tracker`). Candle store and alarm log: the app data folder (`%APPDATA%\etf-tracker\candles.sqlite` on Windows).

## Build

Needs Rust (stable), Node 20+, and on Windows the WebView2 runtime (part of Windows 11).

```powershell
npm install
npm run vendor
npx tauri dev
```

```powershell
npx tauri build
```

The Windows installer lands in `src-tauri\target\release\bundle\nsis`. macOS (`.app`, `.dmg`) and Linux (`.AppImage`, `.deb`) are built the same way on those systems.

Tests of the core (store, gap filling, candles, trading hours, indicators, alarms):

```powershell
cd src-tauri; cargo test --lib
```

## Layout

| Path | What |
|---|---|
| `src-tauri/src/store.rs` | SQLite candle store and fetched-span coverage |
| `src-tauri/src/providers.rs` | `Provider` trait, Yahoo, Twelve Data, search |
| `src-tauri/src/series.rs` | candle sizes, range limits, 4H and weekly aggregation, Xetra hours |
| `src-tauri/src/indicators.rs` | SMA, Bollinger, RSI (shared by charts and alarms) |
| `src-tauri/src/alarms.rs` | alarm rules with hysteresis, alarm log |
| `src-tauri/src/notify.rs` | `Notifier` trait: desktop, ntfy |
| `src-tauri/src/portfolio.rs` | holdings and importer traits for later |
| `src-tauri/src/lib.rs` | commands, scheduler, tray, windows |
| `ui/` | widget and desk pages; `kit*.css`, `kit.js` and `fonts/` are generated kit copies (`kit.py install --dest ui`), never edited |
| `mockups/` | the approved interactive mockups (`python -m http.server 18490 --bind 127.0.0.1 --directory mockups`) |
