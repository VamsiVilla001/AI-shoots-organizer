# Module map

Scope: the desktop app's frontend (`apps/desktop/src`), which `skwad-server` also serves to a browser. Paths below are relative to it. No module was rebuilt.

Status: **V** verified by an end-to-end test · **R** verified once against a real server · **U** changed or present but not exercised · **N/A** not reachable.

| Module | Owner | Reached from | Depends on | Change in this work | Test | Status |
| --- | --- | --- | --- | --- | --- | --- |
| Boot, sign-in, password change | `App.tsx`, `screens/AuthScreen.tsx` | start | session query | Photo address base is set before anything draws | T06, real | V R |
| Server connect, database setup | `screens/ServerConnectScreen.tsx`, `DatabaseSetupScreen.tsx` | boot | transport | none | real (connect) | R / U |
| Workspace shell, sidebar | `projectWorkspace/ProjectWorkspace.tsx` | after sign-in | route | Reads the address; titles, focus, scroll memory, lazy screens, error boundary | routes, T11 | V |
| Loaded, Processing, Processed | `projectWorkspace/processing.tsx` | sidebar | shoots, jobs | Page comes from the address; one click opens a folder; titled folder pages | routes, T03 | V R |
| Folder and All media | `projectWorkspace/mediaBrowser.tsx`, `components/MediaGrid.tsx` | folder card, search, preview | media query | Filters in the address, selection remembered, tiles and list, checkbox selection | T01, T05, T09 | V R |
| Preview | `components/MediaViewer.tsx`, `useZoom.ts` | any thumbnail or face | media, faces | Addressable, previous/next, zoom, full screen, retry, focus return | T01, T02, T04, T10, T12 | V R |
| Name faces | `projectWorkspace/nameFaces.tsx` | processed folder | clusters, people | Drafts kept, named people link to their photos | T08 | V (R: no faces) |
| Review matches | `screens/ReviewScreen.tsx` | naming page | faces | View button, keyboard selection | routes | V (View button U) |
| Groups and people list | `projectWorkspace/taggedMedia.tsx` | folder step 2 | people | Person and tag pages have addresses; thumbnails preview; tiles and list | T03 | V R |
| Manual grouping | `screens/GroupsScreen.tsx` | Groups | groups | Address; rows usable by keyboard | routes | V R (drag U) |
| Manage people | `screens/PlayersScreen.tsx` | Groups | people | Address; "See photos" | routes | V |
| Export | `screens/ExportScreen.tsx` | folder, Groups, grouping | export engine | Address carries the chosen people | routes | V R (running an export U) |
| Reference people | `projectWorkspace/preProcess.tsx` | header, search | enrolment | Address per person | routes, T07 | V R (enrolling U) |
| Settings, Catalogue exchange | `screens/SettingsScreen.tsx`, `CataloguesScreen.tsx` | sidebar | settings, `.skwad` | Addresses, unsaved warning, folder chooser for publishing | routes | V R (publishing U) |
| Admin | `screens/AdminScreen.tsx` | sidebar, administrators | accounts | Address with guard | T06 | V R |
| Profile | `screens/ProfileScreen.tsx` | sidebar | profile | Unsaved warning | T08 | V |
| Search (Ctrl+K) | `projectWorkspace/commandPalette.tsx` | anywhere | shoots and people queries | New | T14 | V R |
| Camera-card import | `projectWorkspace/cardImport.tsx` | header (desktop only) | native copy | Its notice waits until its section is on screen | preview suite | U (copying) |
| Collections | `projectWorkspace/nestedCollections.tsx`, `smartCollections.tsx` | **address only** (`#/collections`) | projects | Loaded only when opened. Hidden from menus by the owner's decision | routes | V (opens) |
| Albums screen | `screens/AlbumsScreen.tsx` | nothing | | Not rendered anywhere before or after; only `clusterTagKey` is imported | | N/A |

## New code, and why it was needed

| File | Why nothing existing would do |
| --- | --- |
| `route.ts`, `routeHooks.ts` | There was no router: location was about ten `useState` values, so reload and Back lost it. A hash router with no dependency replaces them, and is the only record of location |
| `projectWorkspace/commandPalette.tsx` | No search across folders and people existed. Uses the existing queries; no new index |
| `projectWorkspace/pageBoundary.tsx` | One screen throwing blanked the whole app |
| `components/useZoom.ts` | The viewer had no zoom or pan |
| `components/useMenuKeys.ts` | The three right-click menus had no keyboard handling |
| `components/ViewToggle.tsx` | Tiles/List, shared by two screens |
| `interactive.css` | One place for how things respond, loaded after the older sheets |
| `components/NamePicker.tsx`, `PersonFace.tsx`, `Scrub.tsx`, `MenuButton.tsx`, `ConfirmHost.tsx`, `StarRating.tsx`, `Filmstrip.tsx`, `ViewerSide.tsx` | Shared by naming, groups, preview, files and search; the app had a plain text list, browser pop-ups and no equivalents |
| `projectWorkspace/mergePeople.tsx`, `shortcuts.tsx` | Merging was a drop-down inside Manage people; there was no list of shortcuts |
