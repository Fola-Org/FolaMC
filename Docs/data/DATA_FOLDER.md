# Data Folder — `folamc`

All persistent launcher data lives in a single cross-platform folder.

## Platform paths

| OS | Path |
| :--- | :--- |
| Windows | `%APPDATA%\folamc\` |
| Linux | `$XDG_DATA_HOME/folamc/` (fallback `~/.local/share/folamc/`) |
| macOS | `~/Library/Application Support/folamc/` |

Override with `FOLAMC_HOME=/custom/path` (or the legacy `DAYZ_MC_HOME`,
both accepted, `FOLAMC_HOME` wins) if needed (for testing).

## Directory tree

```
folamc/
├── launcher.conf
├── settings.json
└── Users/
    ├── login_session.json
    └── stored_session.json
```

The whole tree is created automatically at startup by `data::ensure_initialized()`.

## `launcher.conf`

INI-style flat file that controls startup routing.

```ini
#Launcher Config

LOGINSCREEN_SKIPPED="0"
ENGINEPAGE_SELECTED="0"

#End Launcher Config
```

| Key | Values | Behavior |
| :--- | :--- | :--- |
| `LOGINSCREEN_SKIPPED` | `"0"` / `"1"` | `"0"` → show Login screen. `"1"` → skip Login. |
| `ENGINEPAGE_SELECTED` | `"0"` / `"1"` | `"0"` → show Engine Select. `"1"` → skip Engine Select. |

Parser ignores `#` comments and blank lines, and strips surrounding quotes. Writer preserves the `#Launcher Config` / `#End Launcher Config` frame.

## `Users/login_session.json`

Saved account credentials grouped by provider (`user_microsoft`, `user_offline`, `user_elyby`), keyed by username.

```json
{
  "login_session": {
    "user_microsoft": {
      "Player": {
        "Token": "mc_access_token",
        "Session": "ms_refresh_token",
        "UUID": "uuid"
      }
    },
    "user_offline": {},
    "user_elyby": {}
  }
}
```

## `Users/stored_session.json`

The currently active session.

```json
{
  "sessionid": {
    "loggedin": {
      "Username": "Player",
      "Session": "mc_access_token",
      "UUID": "uuid",
      "COOKIE": "ms_refresh_token"
    }
  }
}
```

`COOKIE` is persisted so authenticated CLI commands can read it without re-authenticating.

## `settings.json`

Non-routing user settings (engine choice, version, game args, auto-update). Loaded/saved via `data::load_settings()` / `data::save_settings()`.
