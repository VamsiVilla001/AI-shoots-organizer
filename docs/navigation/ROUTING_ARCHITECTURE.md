# Routing

`src/route.ts` parses and writes the address; `src/routeHooks.ts` connects it to React. The address is the only record of where you are. Addresses are hashes, so the desktop webview and `skwad-server` need no server-side routing.

| Address | Shows | Parameters | Who | If the target is gone |
| --- | --- | --- | --- | --- |
| `#/loaded` (default), `#/processing`, `#/processed` | The three stages | | signed in | |
| `#/media` | Every file | filters | signed in | |
| `#/folder/:id` | One folder's files | filters | signed in | "That folder is no longer here" |
| `#/processed/:id` | Name faces | | signed in | same |
| `#/processed/:id/review` | Review matches | | signed in | same |
| `#/processed/:id/groups` | Groups | `s` | signed in | same |
| `#/processed/:id/grouping` | Manual grouping | | signed in | same |
| `#/processed/:id/people` | Manage people | | signed in | same |
| `#/processed/:id/export` | Export | `people=1,2` | signed in | same |
| `#/people/:id` | One person's files | filters | signed in | "That person is no longer here" |
| `#/tagged/:tag/:value` | Files with a tag value | filters | signed in | empty list |
| `#/reference`, `#/reference/:id` | Reference people | `s` | signed in | replaced by the list |
| `#/settings`, `#/settings/catalogues` | Settings | | signed in | |
| `#/profile` | Profile | | signed in | |
| `#/admin` | Accounts | | administrators | members are sent to Loaded with a notice |
| `#/collections` | Collections | | signed in | |
| anything else | "That page does not exist" | | | |

Filters: `q`, `type`, `person`, `from`, `quality`, `rating`, `flag`, `sort`, `tag`, `value`. Any address may add `preview=:mediaId`.

## History rules

| Action | History |
| --- | --- |
| Going to a page or record | one new entry |
| Typing a search, changing a filter or page | replaces |
| Opening a preview | one new entry |
| Previous / next inside it | replaces |
| Close or Escape after opening it here | goes back |
| Close after a pasted link or reload | replaces with the page underneath |

No legacy addresses existed, so there is nothing to redirect.

## What is restored, and by whom

| State | Owner | Lasts |
| --- | --- | --- |
| Page, record, filters, search, sort, page number | the address | reload, Back, a copied link |
| Scroll position | `useScrollMemory` | this window |
| Selection, half-typed face names | `useRemembered` | this window, cleared when the account changes |
| Tiles or List, theme, recent places | local storage | across sessions; recent is per account |
| Server records | TanStack Query | as before |

## Guards and recovery

- Permission: the server still enforces every command. The address guard only avoids showing Admin to members.
- Unsaved changes: Settings and Profile ask before leaving, including Back and closing the window.
- A screen that throws shows its own message; the sidebar and Back keep working.

## Limits

- Obsolete requests are not cancelled; query keys keep a late answer from replacing a newer one.
- The desktop window has no address bar, so copying a link is only practical from the server's web page.
