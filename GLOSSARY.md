# Glossary

One row per concept. Code names are generic and stable. UI names can change.

| UI name | Code name | Where defined | Notes / old names |
| --- | --- | --- | --- |
| Board | `Board` | src/board.rs | What a `.refboard` file holds |
| Item | `Item` | src/board.rs | One thing on the board: placed media or a note |
| Media | `Media` | src/board.rs | The file behind an item. The same file is stored once, however many items show it |
| Vector | `MediaKind::Vector` | src/board.rs | SVG, PDF, AI |
| Note | `Content::Note` | src/board.rs | Text on the board |
| Media panel | `Action::Panel` | src/chrome.rs | N |
| Solo | `App::solo` | src/app.rs | As in Create |
| Click-through | `Action::ClickThrough` | src/app.rs | |
| All commands and keys | `COMMANDS` | src/keymap.rs | The one place for their names |
