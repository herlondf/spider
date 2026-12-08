# Google sign-in and settings sync

Spider keeps its synced settings in the **app data folder** of the user's own
Google Drive: a hidden folder only Spider can read, which does not count
towards anything the user sees in Drive. There is no Spider server.

To sign in, Spider needs a Google **OAuth client** of type *Desktop app*.
Release builds get it at compile time; a self-built Spider either sets it when
building or enters it in Settings > Account & Sync > Advanced.

## 1. Create the Google Cloud project

1. Open <https://console.cloud.google.com/> and create a project (for example
   `spider`).
2. **APIs & Services > Library**: search for **Google Drive API** and click
   **Enable**.

## 2. Consent screen

1. **APIs & Services > OAuth consent screen** (also called *Google Auth
   Platform > Branding*).
2. User type **External**. App name `Spider`, a support email, and the
   developer contact email.
3. **Data access / Scopes**: add
   - `openid`, `.../auth/userinfo.email`, `.../auth/userinfo.profile`
   - `https://www.googleapis.com/auth/drive.appdata`

   `drive.appdata` is a *non-sensitive* scope, so the app does not need
   Google's verification to be published.
4. **Audience**: while the app is in *Testing*, only the test users listed
   there can sign in (and refresh tokens expire after 7 days). Click
   **Publish app** to move it to *In production* for everyone.

## 3. OAuth client

1. **APIs & Services > Credentials > Create credentials > OAuth client ID**.
2. Application type **Desktop app**, name `Spider desktop`.
3. Copy the **Client ID** and **Client secret**. For desktop apps the secret
   is not really secret (it ships inside the program); Google's sign-in is
   protected by PKCE and the loopback redirect instead.

No redirect URI needs to be registered: desktop clients accept
`http://127.0.0.1:<any port>`, which Spider opens for the few seconds of the
sign-in.

## 4. Give the client to Spider

Either build with it:

```sh
SPIDER_GOOGLE_CLIENT_ID=1234-abc.apps.googleusercontent.com \
SPIDER_GOOGLE_CLIENT_SECRET=GOCSPX-... \
cargo build --release
```

(in CI, store both as repository secrets and pass them as environment
variables to the release build), or open **Settings > Account & Sync >
Advanced** and paste them in *Client ID* and *Client secret*.

## How it works

- **Sign-in**: the system browser opens Google's page; Spider listens on
  `127.0.0.1` for the answer and checks the `state` value and the PKCE (S256)
  verifier. The refresh token is kept in Spider's settings file, encrypted
  with a random key stored in `sync.key` next to it (readable only by the
  user). Signing out revokes the token at Google and deletes it here.
- **The synced file** is `spider-settings.json` in the app data folder. It
  has a format number, a version that grows with each upload, and one section
  per part of the settings, each with the time it last changed. On each sync
  the newer copy of each section wins. Sync runs at startup, after signing in,
  a few seconds after a synced setting changes, every 15 minutes, and with
  *Sync now*. Offline, changes wait and are uploaded on the next try.
- **Never synced**: window size and position, open tabs, caches, the path of
  git, the terminal and external tools, and other things of one computer.
- **Tokens and API keys** are taken out of the sections and uploaded
  encrypted: the key is derived from the *sync password* with Argon2id
  (random salt; its parameters are stored with the data) and the data is
  sealed with XChaCha20-Poly1305. The derived key is kept on this computer
  (encrypted with `sync.key`) so the password is asked once per computer.
  Losing the password loses only the synced secrets: set a new one and sign
  in to the accounts again. *Sync them* can also be turned off.
- **Repositories** are matched on other computers by their remote URL
  (`git@github.com:a/b.git` and `https://github.com/a/b` are the same).
  Those not cloned there are listed in the Repository Manager under
  *Not on this computer*, with a *Clone…* button.
- **Delete synced data** (Advanced) removes the file from Drive and signs out.
  Users can also remove Spider's access at
  <https://myaccount.google.com/permissions>.
