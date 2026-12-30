# Startup Flow

FolaMC uses two flags in `launcher.conf` to decide which screen to show at startup.

## Routing table

| `LOGINSCREEN_SKIPPED` | `ENGINEPAGE_SELECTED` | First screen shown |
| :--- | :--- | :--- |
| `"0"` | any | **Login** |
| `"1"` | `"0"` | **Engine Select** |
| `"1"` | `"1"` | **Main Dashboard** |

The two checks are sequential:

```
if LOGINSCREEN_SKIPPED == "0" and no active session -> Login
else if ENGINEPAGE_SELECTED == "0"                  -> Engine Select
else                                                -> Main Dashboard
```

## State transitions

### After Microsoft login succeeds
1. Save account to `Users/login_session.json`.
2. Save active session to `Users/stored_session.json`.
3. Set `LOGINSCREEN_SKIPPED="1"`.
4. Navigate to Engine Select.

### Offline mode (desktop + Android)
Offline mode lives in the launcher's **account manager** and in the top
bar's **account dropdown** — never on the main menu's login page:

- Top bar ▸ account ▸ **Offline login** → the offline form (player name →
  "Create offline profile").
- Settings ▸ Account ▸ "Add account" ▸ **Offline profile** → the same form.

No Microsoft account is needed first. A Microsoft, Ely.By or offline account
may download and play Horizon alike (`rust::launch::require_account` refuses
only a missing account).

Until an account exists, the account chip says "Not signed in".

### When user clicks "Not now" on Login
1. Set `LOGINSCREEN_SKIPPED="1"`.
2. Navigate to Engine Select.

### When user chooses an engine on Engine Select
1. Save engine choice to `settings.json`.
2. Set `ENGINEPAGE_SELECTED="1"`.
3. Navigate to Main Dashboard.

## Resetting onboarding

Delete `launcher.conf` (or set both flags to `"0"`) to replay the first-launch flow on next start:

```bash
rm "$(dirs::data_dir)/dayz-mc/launcher.conf"
```
