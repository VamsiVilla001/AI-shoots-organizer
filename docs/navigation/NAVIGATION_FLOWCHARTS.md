# Navigation flows

## Before (last commit, `5d8867c`)

```mermaid
flowchart TD
    Start --> Projects
    Projects -->|double-click| Collection
    Sidebar --> Projects
    Sidebar --> Processing[Media Processing]
    Sidebar --> Settings
    Processing -->|double-click| Folder
    Folder -->|double-click| Preview
    Preview -->|close| Folder
    Folder -->|Back or reload| Lost[App leaves or restarts at Projects]
```

## Now: the main workflow

```mermaid
flowchart TD
    Loaded["#/loaded"] -->|Start| Processing["#/processing"]
    Processing -->|finishes| Processed["#/processed"]
    Processed -->|click folder| Faces["#/processed/:id"]
    Faces -->|Save name| Faces
    Faces -->|Continue| Groups["#/processed/:id/groups"]
    Groups -->|click name| Person["#/people/:id"]
    Groups -->|Export| Export["#/processed/:id/export"]
    Faces -->|See all files| Folder["#/folder/:id"]
    Folder -->|click photo| Preview["?preview=:id"]
    Person -->|click photo| Preview
    Preview -->|All files in this folder| Folder
    Preview -->|person chip| Person
    Preview -->|Close, Escape, Back| Back[Same list, same place]
```

## Ways in from anywhere

```mermaid
flowchart LR
    K[Ctrl+K] --> Pages
    K --> Folders
    K --> People
    K --> Search["#/media?q="]
    N[Notice: View] --> Target[The thing it is about]
    L[Pasted link] --> Guard{signed in?}
    Guard -->|no| SignIn --> Target2[The linked page]
    Guard -->|yes| Target2
    Target2 --> Exists{exists?}
    Exists -->|no| Recover[Message and a way back]
```
