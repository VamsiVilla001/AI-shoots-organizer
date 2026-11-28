# Local JSON authentication

SKWAD does not require Supabase for login. The desktop reads a versioned JSON
credential file and verifies Argon2id password hashes locally.

By default the file lives in the library folder, so a team sharing one library
over the network shares one set of accounts. On a machine with no shared
library configured that is:

```text
%APPDATA%\com.skwad.mediaorganiser\auth\credentials.json
```

Set `SKWAD_AUTH_FILE` before launching the app to use a different local or LAN
path. The file must be readable for login and writable when an administrator
changes an account. See [the shared library](shared-library.md) for pointing a
whole team at one folder.

## First sign-in: no shared password

No account starts on a password that anybody else knows. An earlier build gave
every seeded account the same password, which is in this repository's history;
nothing accepts it any more.

- The first launch with no credential file writes the team roster. Every
  account gets its own random password, which is thrown away, so the account
  exists but cannot be signed in to yet.
- The one exception is the first administrator. Its password is written once
  to `first-admin-password.txt`, next to `credentials.json`. Whoever runs the
  app or the server reads it there. The file is deleted when that account's
  password changes.
- The administrator then gives each person a password with **Reset password**
  in the Users panel. Each one is generated for that account only.
- A credential file from an older build that has no administrator adopts the
  roster once, adding the missing accounts the same way and without touching
  the passwords of accounts that are already there. After that the admin panel
  owns the file: an account an administrator removes stays removed.

On the server every seeded, new or reset account must choose its own password
at first sign-in (`mustChangePassword: true`). The desktop app does not ask.
That switch is `AppState::set_enforce_password_change`, which the server turns
on at start-up.

### A credential file from the shared-password build

When the server starts on a credential file written by that build, it locks
every account still on the old shared password by giving it a random one. If
that leaves no administrator who can sign in, the first locked administrator
gets a `first-admin-password.txt` as above. Accounts whose owners chose their
own password are not touched. This happens once per file; a
`.shared-seed-retired` file beside the credentials records it. The desktop app
leaves an existing file as it is.

### Wrong passwords

Five wrong passwords for one account within ten minutes lock that account for
five minutes, then ten, twenty, forty and at most sixty for each repeat. A
correct password clears the count. The limit is per account, so someone who
knows an email address can keep that account locked by guessing; the first
lock is short for that reason. The count is kept in memory and starts again
when the app or server restarts.

The server also counts wrong passwords per network address, whichever accounts
they were for: 30 in ten minutes lock that address for five minutes, then ten,
twenty, forty and at most sixty, and the same 429 answer applies. It is looser
because a whole office can sit behind one address. Requests from the server's own
machine are never counted, since a reverse proxy on that machine makes every
caller look local. Behind such a proxy this limit does nothing and the
per-account one is all there is.

## Roles and the admin panel

Every account is an `admin` or a `member`. Administrators get a **Users** panel
(Settings → Users in the project workspace, or the Users item in the classic
sidebar) and can:

- add an account, with a temporary password generated for that account,
- rename an account, change its role, enable or disable it,
- reset any account's password,
- remove an account.

The backend refuses to let an administrator remove their own access, delete the
account they are signed in with, or leave the workspace with no enabled
administrator. Members never see the panel, and the commands behind it reject
non-administrators, so hiding the tab is not the only thing protecting it.

## Add or reset a user from the command line

The provisioning binary still works and is the way in if nobody can sign in. It
prompts for the password without echoing it and never writes plaintext:

```powershell
cargo run -p skwad-desktop --bin skwad-credentials -- `
  --file "$env:APPDATA\com.skwad.mediaorganiser\auth\credentials.json" `
  --email "person@example.com" `
  --display-name "Person Name" `
  --role admin
```

`--role` is `member` unless given. Running it for an existing email resets that
account to the entered password.

## File shape

```json
{
  "version": 1,
  "users": [
    {
      "id": "stable-uuid",
      "email": "person@example.com",
      "displayName": "Person Name",
      "passwordHash": "$argon2id$...",
      "enabled": true,
      "mustChangePassword": false,
      "role": "member"
    }
  ]
}
```

`role` is optional; a record without one is a member. Do not add plaintext
`password` fields — the file is rejected if you do. Protect the file with
operating-system permissions and do not commit it.

Profiles are not stored in this credential file. Each installation stores
editable profile metadata in SQLite under the authenticated account ID, which
is shared with the rest of the team when the library is.
