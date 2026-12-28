# Glossary

One row per concept. Code names are generic and stable. UI names can change.

| UI name | Code name | Where defined | Notes / old names |
| --- | --- | --- | --- |
| Board | `Board` | src/board.rs | What a `.refboard` file holds |
| Item | `Item` | src/board.rs | One thing on the board: placed media, a note, a palette or a task list |
| Media | `Media` | src/board.rs | The file behind an item. The same file is stored once, however many items show it |
| Vector | `MediaKind::Vector` | src/board.rs | SVG, PDF, AI |
| Note | `Item::note`, `notes::Kind` | src/notes/mod.rs | Any of the four: card, sticky, text or pin |
| Card | `Content::Note` | src/notes | T. The first line is its name. Was the only "Note" until 2026-12-28, which is why the code says so |
| Sticky, paper | `Content::Sticky`, `Paper` | src/notes | Square, in one of five colours. The letters fill it |
| Text | `Content::Text` | src/notes | Letters without a ground, also on top of a picture |
| Pin on a picture | `Content::Pin` | src/notes/pins.rs, src/board/noted.rs | A number with a text behind it. Belongs to the picture it stands on. Not the pins of the file window |
| Add menu | `Action::AddMenu`, `ADD` | src/chrome.rs | Shift+A. Everything that can be put on the board. Was Ctrl+A for some hours on 2026-12-28 |
| Put down | `Gesture::Place`, `Placing` | src/placing.rs | What is picked in the Add menu hangs on the pointer until a click |
| Palette | `Content::Palette` | src/palette.rs | A card with colours on the board. Click a colour to copy its hex, drag it to move it |
| Task list | `Content::Tasks`, `Tasks` | src/tasks | Shift+T. A card with things to do and a bar for how far along they are. Its name is the name of the item. Not selected it can only be ticked |
| Task, subtask | `Task`, `Task::sub` | src/tasks/mod.rs | One level of subtasks. A task with subtasks is done when they all are, and only they are counted |
| Photo link | `Link` | src/tasks/mod.rs | The picture a task or an event is about. Drag it onto a photo, or right-click the photo |
| Hide completed | `Tasks::hide`, `Action::HideDone` | src/tasks | "3 hidden" at the bottom of the list shows them again |
| Calendar | `Content::Calendar`, `Calendar` | src/calendar | From the Shift+A menu. A card with a month. Its name is the name of the item. Not selected one can only turn the page. "Month" in the prototype |
| Event | `Entry` | src/calendar/mod.rs | Something on one day or several in a calendar, with words, a photo or both. A photo dropped on a day is an event too |
| Go to today | `Action::Today` | src/calendar/hand.rs | Also a click on the name of the month |
| Pick colors | `Action::PickColors`, `Dropper` | src/dropper.rs | I, as in Create. Click for one colour, swipe for up to six, Shift for more. The palette then follows the pointer until a click |
| Remove color | `Action::RemoveColor` | src/dropper.rs | In the menu on a colour |
| Drawing | `Ink`, `Item::ink` | src/ink/mod.rs, src/board/drawn.rs | What is drawn on a picture, with every step of it. Saved in the board file. The undo of the board never touches it |
| Drawing on the board | `Content::Drawing` | src/board/drawn.rs | Lines on the empty board: a thing of its own, exactly as large as its lines, and picked by them |
| Line | `Stroke` | src/ink/mod.rs, raster.rs | One stroke of the pen or the eraser, in the units of what it lies on |
| Step, version | `Step`, `Ink::enter` | src/ink/mod.rs | Drawing on from an earlier step makes a new version; the old one stays, behind the branch icon on the bar |
| Round | `Ink::start_round` | src/ink/mod.rs | From the pen is taken up until it is put away. Has a time under it on the bar |
| Pen, eraser | `Pen`, `Tool` | src/ink/pen.rs | B and E. Esc puts them away. Ctrl+Z goes back in the drawing meanwhile |
| Color and pen settings | `pen::Panel`, `pen::Settings` | src/ink/bar.rs, colour.rs | Right-click with the pen |
| Delete history | `Action::WipeKeep`, `WipeAll` | src/ink/pen.rs | The drawing stays or goes too. Undo has it back until the board is closed |
| Folder | `Folder`, `Item::group` | src/board/folders.rs, src/folderview.rs | Has a canvas of its own, which one goes into. Was a frame around items until 2026-12-26 |
| Tile | `Folder::tile` | src/board/folders.rs, src/folderview.rs | A folder as seen from outside: a loose pile of up to seven photos, those most like the first in shape, and no larger than that. They fanned out to the sides until 2026-12-28. Had the name and the count under it until 2026-12-26 |
| Canvas | `FolderId`, `Board::at` | src/board/folders.rs | The board itself (0) or the inside of a folder. `Board::at` is the one we are on |
| Path | `App::path_ui` | src/folderview.rs | At the top inside a folder: the canvases around it |
| Move out of folder | `Action::MoveOut` | src/folderview.rs | Also: hold it at the edge of the window, or drop it on the path |
| Group | `Action::Group`, `Item::tie`, `Folder::tie` | src/board/ties.rs | G. Things that are picked and moved together, as in the first version |
| Put in a folder | `Action::Fold` | src/board/folders.rs | Ctrl+G. Was "Group in a folder" |
| Ungroup | `Action::Ungroup` | src/app.rs | Ctrl+Alt+G. Dissolves the group, or else the folder |
| Frame | `Content::Fence`, `Item::fence`, `Folder::fence` | src/board/fences.rs, src/fence.rs | A line around things that is always exactly around them. "Fence" in the code, because `Frame` is a picture on the screen or in a video there. Goes away with the last thing in it |
| Frame selection, Frame this | `Action::Enclose` | src/board/fences.rs | In the right-click menu. "Frame" in the menu for adding is an empty one, `Action::AddFence` |
| Take out of frame | `Action::TakeOut` | src/board/fences.rs | Beside the frame. Dragging it out does the same |
| Remove frame | `Action::Delete` | src/board.rs | X on a frame takes only the line. With what is in it: "Delete with contents", `Action::DeleteInside` |
| Move | `Action::Move` | src/transform.rs | M. Was G, as in Create, until G became Group |
| Frame around the selection (not a Frame) | `Handles`, `Grip` | src/handles.rs | A thin line whose points come near the pointer. Scale, crop, stretch and turn |
| Slide | `Kind::Slide` | src/transform.rs | Ctrl + drag. A cropped picture moves behind its crop, which stands still on the board |
| Media panel | `Panel`, `Action::Panel` | src/panel.rs | N. Dragged by its edge, and far enough in it is gone |
| Solo | `Solo` | src/app.rs | As in Create. New items join it; ending it goes back to the view before |
| Clean view | `Action::CleanView` | src/app.rs | Only the pictures. Esc ends it |
| Fit window to selection | `Action::FitWindow` | src/app.rs | |
| Refs | `Store::give_folder` | src/store.rs | Folder beside the board for files other programs may link to |
| Previous / next frame or item | `Action::FrameBack`, `FrameOn` | src/keymap.rs | Was "One frame back / forward" |
| Window opacity | `Prefs::opacity`, `Fades` | src/seethrough.rs | 0 to 100 %. The bar and what opens from it never go under `FLOOR` (15 %) |
| Background only | `Prefs::background_only` | src/seethrough.rs | In the opacity popover: the pictures stay solid |
| Click-through | `Action::ClickThrough` | src/app.rs | |
| All commands and keys | `COMMANDS` | src/keymap.rs | The one place for their names |
| Updates | `Updates` | src/update | In the right-click menu of the empty board; was a round button in the bar until 2026-12-25. Stable is `main`, Experimental is `experimental` |
| Update home | `paths::home` | src/paths.rs | `%LOCALAPPDATA%\ReferenceApp`, made by tools/setup.ps1 |
| Launcher | `reference-launcher` | launcher/ | Starts the app and swaps versions while it is closed |
| Save, Open board, Add files, Find missing file | `Explorer`, `Files` | src/explorer, src/files.rs | The file window. One window for all four; knows nothing about boards, so that other apps can use it (`Host` says what is this app's own). Was the Save popup and the Windows dialogs until 2026-12-26 |
| Pin in the file window | `Settings::pins` | src/explorer/view/places.rs | A folder kept on the left side of the file window, under the app's name. Only in this app. Not "Always on top", which has the same icon |
| Drives | `Drive` | src/platform/drives.rs | Also remembered network drives that do not answer |
| Next / lower version | `name::version` | src/explorer/name.rs | `v02` at the end of the name |
| Show all subfolders at once | `Explorer::flat` | src/explorer/list.rs | |
