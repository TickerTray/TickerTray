# TickerTray: live stock and ETF charts in your system tray

TickerTray is a free desktop app for Windows, macOS and Linux. A small widget shows live candlestick charts of your ETFs, stocks and indices, and the tray icon (menu bar on macOS, panel on Linux) shows or hides it. One click opens the chart desk, where every chart zooms, scrolls and changes candle size together. Alerts on price, daily moves and indicators reach you on your desktop and on your phone.

Website and downloads: https://tebjan.github.io/TickerTray/

![TickerTray chart desk](site/img/desk-dark.png)

## Features

- The widget shows each ticker as a mini candlestick chart with its change, all on one time axis. It is a normal window; pin it if you want it to stay on top.
- The chart desk has one full-width chart per ticker. Candle size, range, zoom, scrolling and the crosshair move all charts together, and you can unlink any chart.
- Charts use TradingView Lightweight Charts: candles, line or area, wheel zoom and drag to pan.
- Candles come in 15 minutes, 1 hour, 4 hours, 1 day and 1 week, with ranges from one day to five years. Each range picks a suitable candle size.
- Indicators: SMA 50, SMA 200, Bollinger Bands, RSI and volume.
- Alerts fire when a fund falls 10, 15 or 20 % below its 52-week high, drops unusually far in one day, reaches an RSI below 30, closes below its 200-day average, or hits a price you set. They arrive as desktop notifications and, through [ntfy](https://ntfy.sh), on your phone.
- You can track any Yahoo Finance symbol: ETFs such as MSCI World, FTSE All-World, S&P 500 and Nasdaq 100, stocks, indices and crypto. Search by name, ticker or ISIN. Popular UCITS ETFs on Xetra are preset.
- A local candle store opens charts at once and downloads only the bars that are missing. Refreshes follow the candle size and pause outside trading hours.
- The installer is about 3 MB because the app uses the system's web view instead of bundling a browser.
- There is no account and no tracking. Settings and data stay on your computer.
- Light and dark themes follow your system.

## Download

Get the installer for your system from the [releases page](https://github.com/tebjan/TickerTray/releases/latest):

| System | File |
|---|---|
| Windows 10 and 11 | `TickerTray_<version>_x64-setup.exe` |
| macOS (Apple silicon and Intel) | `TickerTray_<version>_universal.dmg` |
| Linux | `TickerTray_<version>_amd64.AppImage` or `.deb` |

The macOS build is not notarised yet, so open it the first time with right-click, Open.

## Use

Click the tray icon to show or hide the widget. Right-click it for the chart desk, pin on top, refresh, pause alerts, settings and quit. A yellow dot on the icon means a new alert.

Click the widget to show the candle sizes and buttons above it and the time axis below; drag the top bar to move it. Click a name to open that chart in the desk. The widget and the desk replace each other.

In the desk, the buttons along the top set candle size and range, the Indicators menu adds indicators, and the Linked toggle couples the charts. The wheel zooms and dragging pans.

The settings sidebar (top left in the desk) holds the refresh interval, your tickers (search, reorder by drag, a price alert per ticker), the alert rules, ntfy push, the data source, the candle store and start with the computer.

Settings live in `%APPDATA%\TickerTray` on Windows, `~/Library/Application Support/TickerTray` on macOS and `~/.config/TickerTray` on Linux.

## Build from source

Needs Rust (stable) and Node 20 or newer; on Windows the WebView2 runtime (part of Windows 11), on Linux `libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev`.

```powershell
npm install
npx tauri dev
```

```powershell
npx tauri build
```

Core tests (candle store, gap filling, candle sizes, trading hours, indicators, alarms):

```powershell
cd src-tauri; cargo test --lib
```

All three systems are built by the GitHub Actions workflow `build` (start it by hand, or push a tag like `v0.1.0` to publish a release).

## How it works

| Part | What |
|---|---|
| `src-tauri/src/store.rs` | SQLite candle store with the time spans already fetched, so only missing bars are downloaded |
| `src-tauri/src/providers.rs` | `Provider` trait: Yahoo Finance (no key) and Twelve Data (free key) as fallback |
| `src-tauri/src/series.rs` | candle sizes, range limits, 4-hour and weekly candles, Xetra trading hours |
| `src-tauri/src/indicators.rs` | SMA, Bollinger, RSI, shared by charts and alarms |
| `src-tauri/src/alarms.rs` | alarm rules with hysteresis and an alarm log |
| `src-tauri/src/notify.rs` | `Notifier` trait: desktop notification, ntfy push |
| `src-tauri/src/lib.rs` | commands, refresh scheduler, tray, widget and desk windows |
| `ui/` | widget and chart desk pages (Lightweight Charts) |
| `site/` | the website (GitHub Pages) |
| `docs/` | product requirements and plan |

Built with [Tauri 2](https://tauri.app) and [TradingView Lightweight Charts](https://www.tradingview.com/lightweight-charts/). Market data from Yahoo Finance; prices can be delayed. Not investment advice.
