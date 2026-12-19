# FolaMC Documentation

Internal reference docs for the FolaMC launcher.

## Index

- [`logging/LOG_LEVELS.md`](logging/LOG_LEVELS.md) — structured log format & `DAYZ_MC_LOG` tags
- [`data/DATA_FOLDER.md`](data/DATA_FOLDER.md) — `folamc/` directory layout, `launcher.conf`, `Users/*.json`
- [`routing/STARTUP_FLOW.md`](routing/STARTUP_FLOW.md) — Login → Engine Select → Dashboard startup routing

## Conventions

- Logs use `[HH:MM:SS] [LEVEL] [module] : message` format.
- All persistent data lives under the platform `folamc` data folder.
- Startup routing is controlled by `launcher.conf` flags.
