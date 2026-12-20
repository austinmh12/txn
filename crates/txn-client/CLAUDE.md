# txn-client

Native async HTTP client for the `txn-server` API, used by the terminal and desktop apps
(the web app calls the same routes with `fetch`). `reqwest` with rustls; no business logic.
Every request is built by `txn_core::api::request::ApiRequest`, so paths and bodies match
the server and the web app.

## API (`src/lib.rs`)

- `Client::sign_in(&ServerUrl, &Credentials, SignInOptions { user_agent, device }) ->
  Result<SignIn, ClientError>` signs in with `POST /api/session` (sending the remembered
  `DeviceToken`, if any, and `user_agent` as the `User-Agent` of every request; default
  `DEFAULT_USER_AGENT` `txn-client/<version>`; apps pass `txn-tui/…` / `txn-desktop/…`).
  `SignIn::Signed(Client)` or `SignIn::TwoFactor(Challenge)`; `SignIn::into_client()` turns a
  challenge into `ClientError::TwoFactorRequired` (what the UIs do until they ask for codes).
  `Challenge::verify(&self, code, remember) -> Verified { client, device: Option<DeviceToken>,
  recovery_codes_left: Option<u32> }` (`POST /api/session/two-factor`; retry the same
  challenge after `WrongCode`; `SignInAgain` → back to the password step). The `Client` keeps
  the server, token and username. Every later call sends `Authorization: Bearer <token>`.
- Two-factor settings: `two_factor() -> TwoFactorStatus`, `start_two_factor_setup(password)
  -> TwoFactorSetup`, `enable_two_factor(code) -> Vec<String>` (recovery codes),
  `disable_two_factor(password)`, `new_recovery_codes(password) -> Vec<String>`,
  `forget_device(DeviceId)`, `forget_all_devices()`. Wrong password → `BadLogin`.
  Signed-in devices: `signed_in_devices() -> Vec<SignedInDevice>` (`GET /api/sessions`, this one first) and
  `sign_out_other_devices() -> u64` (`DELETE /api/sessions`, how many were signed out).
  `DeviceToken` is re-exported from `txn_core::two_factor`.
- `Client` is `Clone + Send + Sync` (an `Arc` inside). Clones share the session, and
  `sign_out(self)` ends it for all of them. `Debug` hides the token.
- `username()`, `server()`; `settings() -> SettingsResponse` (the `UserSettings` plus
  `settings_version`), `save_settings(&UserSettings)`, `change_password(current, new)`.
- Sync: `versions() -> Versions` (`GET /api/version`, polled every `txn_core::sync::POLL_INTERVAL`
  and fed to `txn_core::sync::SyncTracker`); `snapshot()` carries `Snapshot::data_version`.
- Backup: `backup() -> Backup`, `automatic_backups() -> Vec<AutoBackup>` (newest first),
  `automatic_backup(AutoBackupId) -> Backup` (404 for a missing one; restore it with `restore`),
  `restore(password, &Backup) -> RestoreSummary`,
  `reset_all(password) -> DataReset` (`POST /api/data/reset`). A wrong password is
  `ClientError::BadLogin` (show `messages::WRONG_PASSWORD` in the dialog; not signed out); 429
  while locked.
- One method per data route, named and typed like `txn_core::UserStore`'s (`snapshot`, `categories`, `create_category`, `update_transaction_with_matching`, …).
  Wrapper responses are unwrapped (`delete_category` returns the moved count, and so on).
  Repeats: `create_repeat(&RepeatDraft) -> (Repeat, usize)`, `update_repeat(id, &RepeatDraft)
  -> (Repeat, usize)`, `delete_repeat(id) -> usize` (upcoming transactions removed).
  Repeat suggestions (`Snapshot::repeat_suggestions(today)`): `accept_suggestion(&AcceptSuggestion)
  -> (Repeat, attached, created)`, `dismiss_suggestion(&SuggestionKey) -> SuggestionKey`.
  Reconcile: `reconcile(account_id, &ReconcileRequest) -> (Reconciliation, usize)` (cleared
  count; 404 for a missing account, 422 for a mismatch).
  Bulk edit: `update_transaction_with_matching(id, &draft, &bulk, BulkScope)`.
  Budgets: `set_budget(category_id, &BudgetChange) -> Option<Budget>` (`None` after a removal;
  404 for a missing category or entry, 422 for Start or a negative amount); the entries come
  with `snapshot()` (`Snapshot::budgets`).
  Category groups: `set_category_group(category_id, &CategoryGroupChange) -> Option<CategoryGroup>`,
  `rename_category_group(id, name) -> CategoryGroup`, `delete_category_group(id) -> CategoryGroup`,
  `set_group_budget(id, &BudgetChange) -> Option<GroupBudget>`; groups and their budgets come with
  `snapshot()` (`Snapshot::category_groups`, `Snapshot::group_budgets`).
  Import profiles: `import_profiles() -> Vec<ImportProfile>`, `save_import_profile(&ImportProfileDraft)
  -> ProfileSaved` (replaces one of the same name ignoring case; 422 for a bad draft),
  `delete_import_profile(id) -> ImportProfile` (404 when missing); also in `snapshot()`
  (`Snapshot::import_profiles`).
  Low-balance limits: `set_low_balance_limit(account_id, &LowBalanceChange) -> Option<LowBalanceLimit>`
  (`None` after a removal; 404 for a missing account); they come with `snapshot()`
  (`Snapshot::low_balance_limits`).
  Undo: `undo_points() -> Vec<UndoPoint>` (newest first), `undo(UndoId) -> UndoSummary` (404 for
  a missing point).
- Timeouts: 10 s to connect, 120 s per request.

## Errors (`src/error.rs`)

`ClientError`, whose `Display` is what the UI shows:

- `Unauthorized`: a 401 other than a bad login, i.e. the session is gone. Shows
  `NOT_SIGNED_IN`, and the UI returns to sign-in (`is_unauthorized()`).
- `WrongCode` / `SignInAgain`: 401s whose message is `WRONG_CODE` / `SIGN_IN_AGAIN` (the
  two-factor code step); not `is_unauthorized()`.
- `TwoFactorRequired`: from `SignIn::into_client` (shows `TWO_FACTOR_NOT_SUPPORTED`).
- `BadLogin`: a 401 whose message is `BAD_LOGIN` (sign-in, or a wrong password in
  `change_password`, `reset_all` or `restore`; the session is still fine).
- `Server { status, message }`: any other error status; shows the server's message (a 429
  from the sign-in limits reads `too_many_sign_ins`, shown as is).
- `Unreachable { server, reason }`: the request never got a response. Shows
  `server_unreachable(server)`; `reason` is for logs.
- `Encode`, `Decode`: a body couldn't be written or read.

## Tests

`tests/client.rs` starts the real `txn_server::router(db.store())` on `127.0.0.1:0` (tokio +
axum) over a `TestDb` with users "alice" and "bob", and calls every method at least once.
It also covers bad login, unauthorized after sign out, isolation and an unreachable
(closed) port. The server runs with `test_secret_key()`; `mod two_factor` covers the
challenge, `into_client`, wrong code retry, used-up challenge, recovery code, remembered
device, User-Agent label and every settings method. Unit tests in `error.rs` cover the status mapping. Never use `DATABASE_URL`.

```sh
cargo test -p txn-client
cargo clippy -p txn-client --all-targets -- -D warnings
```

To add a route: add the `ApiRequest` builder in core, the handler in `txn-server`, then a
method here that calls `self.call(...)` (JSON answer) or `self.call_empty(...)` (204), plus
a test.
