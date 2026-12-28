# Data Directory Isolation for Local State, IPC, and Credentials

Each **Data Directory** (OS default or `--dataDir` override) independently scopes one running client instance: `config.json` (configured **Servers** and **Desktop Settings**), a separate `bounds-info.json` (**Main Window** geometry and maximized state), a race-free single-instance lock (`std::fs::File::try_lock`) paired with an OS-native local IPC endpoint (`interprocess` Unix domain sockets on Unix, Windows Named Pipes on Windows), and isolated OS keyring credentials. For the default **Data Directory**, OS keyring accounts retain the existing `server:<id>` layout and legacy `"default_session"` migration for backwards compatibility; for any explicit custom `--dataDir`, keyring accounts are namespaced by a stable hash of the canonical path (`profile:<hash>:server:<id>`) and legacy migration is skipped so separate profiles cannot leak or overwrite sessions.

## Considered Options

- **Store Main Window bounds inside `config.json`**: Rejected because high-frequency geometry updates on window move/resize would churn `config.json` and risk contention with **Server** and **Desktop Settings** mutations.
- **Share global `server:<id>` keyring entries across `--dataDir` profiles**: Rejected because launching a fresh `--dataDir` would migrate the host's legacy `"default_session"` and copying a `config.json` across profiles would silently share or overwrite tokens in the OS keyring.
- **Lockfile-only guard or Windows `127.0.0.1` TCP loopback IPC**: Rejected because a lockfile alone cannot focus the running **Main Window** or forward deep-link arguments on a second launch, and loopback TCP on Windows can trigger Firewall/EDR prompts instead of using native Named Pipes.

## Consequences

- Multiple client instances with distinct `--dataDir` paths run concurrently with isolated **Servers**, **Desktop Settings**, **Main Window** bounds, IPC endpoints, and credentials.
- Existing users on the default **Data Directory** require zero migration of `config.json` or OS keyring tokens.
- Future Section 3.12 deep links (`mattermost://`) plug directly into the second-instance IPC channel and `handle_deep_link` hook.
