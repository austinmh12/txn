# Plan: two-factor sign-in with "remember this device" (roadmap "Next suggestions" item 12)

Decisions (2026-12-16, by the user; details filled in by Claude):

- **Factor: authenticator app (TOTP, RFC 6238)**: SHA-1, 30-second steps, 6 digits, accepting one
  step either side; a code (time step) is never accepted twice for the same user. Plus **10 one-time
  recovery codes** (e.g. `abcd-efgh-jk`, 10 random base32-ish characters), each usable once instead
  of a code. Optional per user.
- **The secret is encrypted at rest** with AES-256-GCM under a server key from a new environment
  variable `TXN_SECRET_KEY` (32 bytes, base64; `txn-admin gen-key` prints a new one). Without the key
  the server still runs, but setting up 2FA is refused with a clear message, and a user who has 2FA
  can't sign in ("The server is missing TXN_SECRET_KEY; ask the admin"). Recovery codes and device
  tokens are stored only as SHA-256 hashes (like session tokens), so they need no key.
- **Remember this device: 30 days, fixed** from when it was ticked; afterwards that device asks for a
  code once and can be remembered again.
- **Terminal setup** shows the QR code drawn with half-block characters plus the secret key (grouped
  base32) to type in by hand. Desktop and web draw the QR code too, and show the key.

## Sign-in flow

1. `POST /api/session { username, password, device? }`. `device` is the remembered device token
   (terminal/desktop send it in the body; the web sends it as an HttpOnly cookie `txn_device`).
   - Wrong password: as today (401, counted by the sign-in limits).
   - No 2FA, or a valid unexpired device token **for that user**: as today, `SessionResponse`.
   - 2FA and no valid device: `200 { "two_factor": { "challenge": "<token>" } }` — a random
     challenge, stored hashed, valid 5 minutes, at most 5 code tries. The password is not asked again.
   The response type becomes an untagged enum `SignInResponse::{Session(SessionResponse),
   TwoFactor { challenge }}` in `txn_core::api`.
2. `POST /api/session/two-factor { challenge, code, remember }` → `SessionResponse` plus
   `device: Option<String>` when `remember` (web: also set as the `txn_device` cookie: HttpOnly,
   SameSite=Strict, Secure when `TXN_SECURE_COOKIES`, Max-Age 30 days). `code` is a 6-digit code or
   a recovery code (spaces/dashes ignored, any case). Wrong code: 401 with
   `messages::WRONG_CODE`, counted against the username and IP limits like a wrong password;
   expired/used-up challenge: 401 `messages::SIGN_IN_AGAIN` (client goes back to the password step).
   Using a recovery code says how many are left (status after sign-in).

## Settings → Two-factor sign-in

Routes (all need a session; the ones that change protection also need the **password**):

- `GET /api/two-factor` → `{ enabled, recovery_codes_left, devices: [{ id, label, created_at,
  last_used_at, expires_at, current }] }`.
- `POST /api/two-factor/setup { password }` → `{ secret (base32), uri (otpauth://totp/
  Transactions:<username>?secret=…&issuer=Transactions) }`; stores the secret as **pending**
  (replacing any earlier pending one); 2FA is not on yet.
- `POST /api/two-factor/enable { code }` → `{ recovery_codes: [..10] }` — the code must match the
  pending secret; shown once (UIs offer copy / save to file).
- `POST /api/two-factor/disable { password }` → turns it off, deletes the secret, recovery codes and
  every remembered device.
- `POST /api/two-factor/recovery-codes { password }` → 10 new codes (old ones stop working).
- `DELETE /api/two-factor/devices/{id}` and `DELETE /api/two-factor/devices` (forget one / all).
- Changing the password forgets every remembered device (and, as today, other sessions).
- Device label: from the `User-Agent` (`txn-tui`, `txn-desktop`, or a short browser name such as
  "Firefox on Windows"); the clients set their own User-Agent.

## Core (`txn-core`)

- Migration `20261220000000_two_factor.sql`: `users.totp_secret BYTEA NULL` (nonce + ciphertext),
  `users.totp_pending BYTEA NULL`, `users.totp_last_step BIGINT NULL`; `recovery_codes(user_id,
  code_hash, used_at)`; `remembered_devices(id, user_id, token_hash UNIQUE, label, created_at,
  last_used_at, expires_at)`; `two_factor_challenges(token_hash PK, user_id, expires_at, attempts)`.
  All with `user_id ... ON DELETE CASCADE`; no grants (default privileges).
- `store` (feature `db`): TOTP (`hmac` + `sha1`), AES-GCM (`aes-gcm`), base32; `SecretKey`
  (parsed from base64; Debug hides it); `UserStore`/`Store` methods for every route above,
  `authenticate` unchanged; challenge create/verify/expire; device remember/check/forget; purge of
  expired challenges and devices with `delete_expired_sessions`. TOTP takes the time as an argument
  so tests are exact. Reset all data / restore / undo don't touch 2FA. Backups don't include it.
- Pure (wasm-safe): `api` types and `api::request` builders for every route; `two_factor` module:
  code input normalising/validation for forms, `qr` matrix from the `otpauth` URI (`qrcode` crate,
  no image features) that every UI draws, `format_secret` (groups of 4). All texts in `messages`
  (labels, hints, errors, `recovery_codes_left(n)`, confirmations).
- `testing`: helpers to enable 2FA for a test user with a known secret.

## Server, client, admin

- Server: the routes above, `TXN_SECRET_KEY` (documented in `main.rs` docs, `docker-compose.yml`,
  `docker/README.md`), the device cookie, limits on wrong codes, `User-Agent` labels. Tests in
  `tests/api.rs` for the whole flow (no 2FA, 2FA + code, wrong code limits, recovery code,
  remember/forget device, device of another user ignored, expired device, password change forgets
  devices, missing key).
- `txn-client`: `Client::sign_in` returns `SignIn::{Signed(Client), TwoFactor(Challenge)}` (or
  similar), `Challenge::verify(code, remember) -> (Client, Option<DeviceToken>)`, sends the
  remembered device token, sets its User-Agent; methods for the settings routes.
- `txn-admin`: `gen-key` and `disable-2fa <username>` (also forgets devices).

## UIs (each)

- Sign-in page: after the password, a second step with "Authentication code" (6 digits or a
  recovery code), "Remember this device for 30 days", Sign in / Back. Terminal and desktop keep the
  device token per server + username in their device settings file (next to the remembered server
  and username — **never the password or the TOTP secret**; Sign out does not forget it, "Forget"
  in Settings does); the web relies on the cookie.
- Settings → "Two-factor sign-in": status; Set up… (password → QR + key → code → recovery codes shown
  once with Copy / Save to file and "I've saved them"); Turn off… (password); New recovery codes…
  (password); remembered devices with Forget / Forget all (this device marked).
- Update root CLAUDE.md's "only the server URL and username are remembered" rule to include the
  device token.

## Docs

README Behaviour notes (sign-in, settings, admin, deployment), every touched crate's CLAUDE.md,
`docker/README.md`, tick roadmap item 12.
