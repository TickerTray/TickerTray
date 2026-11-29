# ETF tracker

A TradingView-grade ETF chart desk in the tray of Windows, macOS and Linux: a small always-visible widget with live mini charts of every tracked ETF, a full chart desk where all charts zoom, scroll and switch timeframe together (or each alone), indicators, and buy-opportunity alarms on the desktop and the phone. kitdesign system, Tauri 2 shell.

Status: planning. See [docs/vision-and-plan.md](docs/vision-and-plan.md).

## Mockups

Interactive mockups with sample data, built from the kit and Lightweight Charts v5:

```powershell
python -m http.server 18490 --bind 127.0.0.1 --directory mockups
```

Then open http://127.0.0.1:18490/. The kit files in `mockups/` (kit*.css, kit.js, fonts) are generated copies of the design kit; never edit them.
