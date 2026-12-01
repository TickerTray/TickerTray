<div align="center">

<img src="src-tauri/icons/128x128.png" width="88" height="88" alt="">

# TickerTray

Live stock and ETF charts in your system tray.

[![Release](https://img.shields.io/github/v/release/TickerTray/TickerTray?label=release&color=5b6ee1)](https://github.com/TickerTray/TickerTray/releases) [![License](https://img.shields.io/github/license/TickerTray/TickerTray?color=5b6ee1)](LICENSE) ![Windows, macOS, Linux](https://img.shields.io/badge/Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-3a3f4b)

[Download](https://github.com/TickerTray/TickerTray/releases) · [Website](https://tickertray.github.io/)

</div>

![The TickerTray chart desk with the widget in front of it](docs/img/hero.jpg)

TickerTray keeps a small widget with a live candlestick chart for each of your tickers on the desktop. Clicking a name opens the chart desk with full charts and indicators. The installer is 3 MB, and popular ETFs are in the list from the first start.

## Features

- Widget with a live mini chart per ticker, pinned on top only if you want it
- Chart desk with linked charts, candles from 5 minutes to 1 week, SMA, Bollinger Bands, RSI and volume
- Any symbol Yahoo Finance knows: ETFs, stocks, indices, crypto. Search by name, ticker, ISIN, WKN or a pasted link, or paste a broker export or depot page and add every holding at once
- A few calm alerts a year per ticker, on the desktop and on your phone after scanning one QR code
- About 120 MB of memory with the widget open and 4 MB while it sits in the tray (Windows 11)
- Light and dark theme, following the system or your choice

<p align="center">
  <img src="site/img/desk-light.png" width="49%" alt="The chart desk in the light theme">
  <img src="site/img/desk-dark.png" width="49%" alt="The chart desk in the dark theme">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: light)" srcset="site/img/widget-open-light.png">
    <img src="site/img/widget-open-dark.png" width="420" alt="The widget after a click, with candle sizes and buttons above the rows">
  </picture>
</p>

## Download

| System | File on the [releases page](https://github.com/TickerTray/TickerTray/releases) |
|---|---|
| <img src="site/img/os-windows.svg" width="16" height="16" alt=""> Windows 10 and 11 | `TickerTray_<version>_x64-setup.exe` |
| <img src="site/img/os-apple.svg" width="16" height="16" alt=""> macOS, Apple silicon | `TickerTray_<version>_aarch64.dmg` |
| <img src="site/img/os-apple.svg" width="16" height="16" alt=""> macOS, Intel | `TickerTray_<version>_x64.dmg` |
| <img src="site/img/os-linux.svg" width="16" height="16" alt=""> Linux | `TickerTray_<version>_amd64.AppImage` or `.deb` |

The installers are not signed yet. Windows shows a SmartScreen notice on the first start (More info, Run anyway), and on macOS you open the app the first time with right-click, Open. The installer needs no admin rights.

## Using it

The tray icon shows and hides the widget; its right-click menu has the chart desk, refresh, pause alerts and quit. A yellow dot on the icon means a new alert.

A click on the widget shows the candle sizes and buttons above it. A click on a name opens that chart in the desk. In the desk the wheel zooms, dragging pans, and Reset view (or the R key) brings every chart back to the chosen range.

Settings open from the top left of the desk, or with Ctrl+K straight into the add field. Removed tickers stay under Recently removed for 30 days. Export and Import there move your tickers, alerts and phone link to another computer.

From version 0.3.0 on, TickerTray updates itself: a new version downloads in the background, and "Restart to update" in the tray menu or the settings installs it (Quit installs it too). Updates are signed, and the settings can switch them to Notify only or Off.

## Alerts

I tuned the rules on five years of daily prices until a normal ETF raised about 4 to 7 alerts a year:

| Alert | When |
|---|---|
| Down from the high | 10, 20 or 30 % below the high of the past year. Volatile tickers such as Bitcoin get wider steps |
| Back at the high | After a fall of at least 10 % |
| Unusual day | A daily move beyond 3 standard deviations, up or down, at most once a week |
| Your prices | A lower and an upper price per ticker |

Bigger weeks and months, a monthly 10-month trend check, the 200-day average and a savings-plan reminder can be switched on in the settings. Several alerts from one check arrive as one notification, and none of them says buy or sell.

For phone alerts, click Link phone in the settings and scan the QR code. Android needs one tap in the free [ntfy](https://ntfy.sh) app. On iPhone you paste a code once, because the ntfy app there cannot open links yet.

## Privacy

TickerTray has no account and no server of its own. To get prices, it sends your ticker symbols to Yahoo Finance. ISIN and WKN searches go to OpenFIGI. A linked phone receives its alerts through ntfy.sh on a random topic the app creates. Settings, the alert log and the candle store stay on your computer:

| System | Folder |
|---|---|
| Windows | `%APPDATA%\TickerTray` |
| macOS | `~/Library/Application Support/TickerTray` |
| Linux | `~/.config/TickerTray` and `~/.local/share/TickerTray` |

## Build from source

You need Rust (stable) and Node 20 or newer. Linux also needs `libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev`; Windows 11 already has the WebView2 runtime.

```powershell
npm install
npx tauri dev                    # run with live reload
npx tauri build                  # installer in src-tauri/target/release/bundle
cd src-tauri; cargo test --lib   # core tests
```

A version tag (`v` and the version number) makes the `build` workflow publish installers for all three systems.

## How it works

The core is Rust, in `src-tauri/src`:

| File | Job |
|---|---|
| `store.rs` | SQLite candle store that knows which time spans it holds, so only missing bars are downloaded |
| `providers.rs` | Yahoo Finance and search (no key), OpenFIGI for ISIN and WKN, Twelve Data as an optional fallback |
| `series.rs` | Candle sizes, 4-hour and weekly candles, each exchange's trading hours |
| `indicators.rs` | SMA, Bollinger Bands and RSI, shared by the charts and the alerts |
| `alarms.rs` | Alert rules and the alert log |
| `notify.rs` | Desktop notifications, ntfy push and phone linking |
| `lib.rs` | Commands, refresh scheduler, tray and windows |

The widget and desk pages are in `ui`, the website in `site`.

## Credits

Built with [Tauri 2](https://tauri.app) and [TradingView Lightweight Charts™](https://www.tradingview.com/lightweight-charts/). Market data from Yahoo Finance; prices can be delayed. Background photo in the header image by [Thomas Bresson](https://commons.wikimedia.org/wiki/File:Vallee-brouillard.jpg), CC BY 3.0.

Not investment advice.

## License

[Apache License 2.0](LICENSE)
