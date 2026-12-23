# UX findings

P1 blocks a task or loses work; P2 is frequent friction; P3 is polish.

| P | Finding | Affects | Resolution | Evidence |
| --- | --- | --- | --- | --- |
| P1 | Reload or Back lost your place; Back could leave the app | everyone | Addresses | baseline run; T03, T04 |
| P1 | A screen throwing blanked the whole app | everyone | Error boundary | found while testing |
| P1 | A linked preview had no picture on a cold start | link users | Photo base set before drawing | caught by T01 |
| P1 | Settings and Profile edits lost silently | everyone | Warning | T08 |
| P1 | Face boxes were drawn above the faces, and tall photos cut off, when the preview's top bar was tall | everyone | The photo is sized to the space it has | reported from the pilot; "face boxes" test |
| P1 | A screen with many loaded faces could go blank: `FaceCrop` redrew itself until React gave up | large folders | Measured once, after drawing | failed 27 of 66 tries before, 0 since; "a screen full of faces" test |
| P1 | A started folder vanished from its stage | everyone | Finished rows on Loaded and Processing | reported by the owner; "a started folder stays" test |
| P2 | Folders and photos needed a double-click | everyone | One click | baseline run; T03 |
| P2 | No next/previous or zoom in the preview | everyone | Added | T01 |
| P2 | Selecting and previewing competed for the click | everyone | Click previews; checkbox, Ctrl or Shift selects | T01 |
| P2 | No way to jump to a person or folder | frequent users | Ctrl+K | T14 |
| P2 | Publishing needed a folder opened earlier, else dead end | catalogue users | Folder chooser | screen verified; publishing untested |
| P2 | Menus and some rows were mouse-only | keyboard users | Keyboard handling | T10 |
| P3 | Every folder page repeated a large section heading | everyone | Titled by folder or person | screenshots |
| P3 | Phone width: header buttons overlapped the logo | browser users | Fixed | screenshots 375 px |
| P3 | Naming rows lost their layout | everyone | Fixed | screenshots |

Before and after images are written to `.data/e2e/` (not committed). "Before" exists only for the committed baseline's first screen and card click.

## Not applicable

Dashboard metrics, favourites and pinned modules, inline table editing, drawers: the product has no dashboard, three sidebar entries, and no records needing them.

## Still open

- Recognition with real faces was not rerun after this work: the real-server photos had no faces.
- The desktop (Tauri) window itself, a screen reader, and a real touch device were not tested.
- Contrast and WCAG 2.2 AA were not audited systematically.
- Timing before and after was not measured; only build size: first-load script 483.8 kB → 370.6 kB (gzip 139.4 → 113.5), styles 84.0 → 93.2 kB.
- Lists hide photo thumbnails in people rows below 1100 px.
- Collections (hidden) still uses the browser's confirmation.

## Jev scores for the interactive pass (0 to 3, same sample data)

| Screen | Clarity before → after | Polish before → after |
| --- | --- | --- |
| Name faces | 2.05 → 2.58 | 1.76 → 2.29 |
| Loaded media | 1.54 → 1.98 | 2.06 → 2.06 |
| Groups | 2.46 → 2.50 | 2.46 → 2.32 |
| Preview | 2.74 → 2.27 | 1.64 → 1.94 |

The preview scores lower for clarity and was kept on measurement: at 1440×900 a photo of four is drawn 8% larger, and naming its three strangers takes no clicks instead of three.
