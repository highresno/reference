# Components

| Concept | Shared component | Where |
| --- | --- | --- |
| Icon button | `icon_button` | src/chrome.rs |
| Button with icon and name in the bar | `tool_button` | src/chrome.rs |
| Row in a menu, list or search, also with an icon | `row`, `row_with` | src/chrome.rs |
| Button in a dialog | `button` | src/chrome.rs |
| Switch | `toggle` | src/chrome.rs |
| Text field | `field` | src/chrome.rs |
| Popover and menu surface | `popover` | src/chrome.rs |
| Dialog | `dialog` | src/chrome.rs |
| Fading part of the frame | `App::fade`, `Fades` | src/seethrough.rs |
| Short message | `App::say`, `App::complain` | src/app.rs |
| Colours, sizes, fonts, icons | `Tokens` and constants | src/theme.rs |
| Move, scale, rotate | `Transform` | src/transform.rs |
| Things that are laid out while some of them hang together | `as_wholes` | src/board/fences.rs |
| Frame around the selection | `Handles` | src/handles.rs |
| Pointer of our own | `Cursors` | src/cursor.rs |
| Round point to take hold of | `dot` | src/handles.rs |
| A folder seen from outside | `App::draw_tile` | src/folderview.rs |
| Something on a canvas, also one seen from outside | `App::draw_unit` | src/folderview.rs |
| Rounded corners, each its own, also turned | `rounded` | src/palette.rs |
| Card with colours | `App::draw_palette` | src/palette.rs |
| Card with tasks, and what lies where on it | `App::draw_tasks`, `Card` | src/tasks/card.rs |
| Text on a card, sharp and broken the same at every zoom | `Letters`, `Face` | src/letters.rs |
| A note, and what lies where on it | `App::draw_note`, `Look` | src/notes/look.rs |
| Pins and their text | `App::draw_pins`, `pin_at` | src/notes/pins.rs |
| Writing in a note | `App::write_note`, `note_editor` | src/notes/write.rs |
| Card with a month, and what lies where on it | `App::draw_calendar`, `Month` | src/calendar/month.rs |
| Small picture on a card | `App::draw_small_picture` | src/tasks/card.rs |
| Icon on a card | `Face::sign` | src/letters.rs |
| Ground behind the things on a canvas | `App::draw_plate` | src/folderview.rs |
| Message with buttons in the corner | `Card` | src/update/mod.rs, view.rs |
| One choice of a few, side by side | `choice` | src/chrome.rs |
| Picture in a tile, with icon while it is not there | `tile_picture` | src/chrome.rs |
| Anything about finding or naming a file | `Explorer` through `App::ask_save`, `ask_open`, `ask_files`, `ask_lost` | src/explorer, src/files.rs |
| Small picture of a file on disk | `thumbnail::make` | src/thumbnail.rs |
| Color disc, brightness, plain slider, color to press | `disc`, `brightness`, `track`, `swatch` | src/ink/colour.rs |
| Loupe | `App::draw_loupe` | src/dropper.rs |
| Message with an Undo button | `App::say_with_undo` | src/app.rs |
| Lines as pixels | `raster::picture`, `Layers` on the graphics card | src/ink/raster.rs, layers.rs |
