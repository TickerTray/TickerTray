# TickerTray: live stock and ETF charts in your system tray

**TickerTray** is a free, lightweight desktop app that keeps live candlestick charts of your ETFs, stocks and indices one glance away. A small always-on-top widget sits on your desktop or in the system tray (Windows), menu bar (macOS) or panel (Linux); one click opens a full chart desk where all charts zoom, scroll and switch timeframe together. Indicators and buy-the-dip alarms tell you when a fund falls into a buying zone, on the desktop and on your phone.

**Website and downloads:** https://tebjan.github.io/TickerTray/

![TickerTray widget and chart desk](site/img/hero.png)

## Features

- **Desktop widget and tray icon:** every tracked ticker as a live mini candlestick chart on one shared time axis. Pin it on top, or hide it in the tray.
- **Synced multi-chart desk:** one full-width chart per ticker; candle size, range, zoom, scroll and crosshair move all charts together. Unlink any chart to move it alone.
- **TradingView-style charts:** powered by TradingView Lightweight Charts, with candles, line or area, wheel zoom, drag to pan.
- **Ranges from 1 day to 5 years:** 15-minute, hourly, 4-hour, daily and weekly candles, each range picks the right candle size automatically.
- **Indicators:** SMA 50, SMA 200, Bollinger Bands, RSI and volume.
- **Buy-the-dip alarms:** below the 52-week high (10/15/20 %), unusual daily drop, RSI oversold, below the 200-day average, and your own price levels. Desktop notifications and free phone push through [ntfy](https://ntfy.sh).
- **Any Yahoo Finance symbol:** ETFs (MSCI World, FTSE All-World, S&P 500, Nasdaq 100, emerging markets), stocks, indices and crypto. Search by name, ticker or ISIN. Popular UCITS ETFs on Xetra are preset.
- **Fast and frugal:** a local candle store opens charts instantly and downloads only missing bars; refreshes follow the candle size and pause outside trading hours.
- **Small:** about 3 MB installer, about 7 MB app, no browser engine bundled (uses the system web view).
- **Private:** no account, no tracking, no cloud. Settings and data stay on your computer.
- **Light and dark theme**, following your system.

## Download

Get the latest installer for your system from the [releases page](https://github.com/tebjan/TickerTray/releases/latest):

| System | File |
|---|---|
| Windows 10 and 11 | `TickerTray_<version>_x64-setup.exe` |
| macOS (Apple Silicon and Intel) | `TickerTray_<version>_universal.dmg` |
| Linux | `TickerTray_<version>_amd64.AppImage` or `.deb` |

The macOS build is not notarised yet: open it the first time with right-click, Open.

## Use

- **Tray icon:** click to show or hide the widget; right-click for the chart desk, pin on top, refresh, pause alarms, settings and quit. A yellow dot on the icon means a new alarm.
- **Widget:** move the mouse over it to show candle sizes and buttons; drag the top edge to move it. Click a name to open that chart in the desk.
- **Chart desk:** candle size and range buttons, Indicators menu, Linked toggle; the wheel zooms, drag pans. The widget and the desk replace each other.
- **Settings** (sidebar, top left in the desk): refresh interval, tickers (search, reorder by drag, price alarm per ticker), alarm rules, ntfy push, data source, candle store, start with the computer.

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
