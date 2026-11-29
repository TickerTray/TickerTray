# TickerTray: live stock and ETF charts in your system tray

TickerTray is a simple, lightweight stock and ETF tracker for Windows, macOS and Linux. It lives in the system tray.

Website and downloads: https://tebjan.github.io/TickerTray/

![TickerTray chart desk](site/img/desk-dark.png)

## Features

- Desktop widget with a live candlestick chart per ticker
- Chart desk with synced charts and indicators (SMA, Bollinger Bands, RSI, volume)
- Alerts on price, daily moves and indicators, on the desktop and the phone (ntfy)
- Any Yahoo Finance symbol: ETFs, stocks, indices, crypto
- 3 MB installer, no account, no tracking, data stays on your computer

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
