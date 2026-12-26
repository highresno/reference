# Components

| Concept | Shared component | Where |
| --- | --- | --- |
| Icon button | `icon_button` | src/chrome.rs |
| Button with icon and name in the bar | `tool_button` | src/chrome.rs |
| Row in a menu, list or search | `row` | src/chrome.rs |
| Button in a dialog | `button` | src/chrome.rs |
| Switch | `toggle` | src/chrome.rs |
| Text field | `field` | src/chrome.rs |
| Popover and menu surface | `popover` | src/chrome.rs |
| Dialog | `dialog` | src/chrome.rs |
| Fading part of the frame | `App::fade`, `Fades` | src/seethrough.rs |
| Short message | `App::say`, `App::complain` | src/app.rs |
| Colours, sizes, fonts, icons | `Tokens` and constants | src/theme.rs |
| Move, scale, rotate | `Transform` | src/transform.rs |
| Frame around the selection | `Handles` | src/handles.rs |
| Pointer of our own | `Cursors` | src/cursor.rs |
| Round point to take hold of | `dot` | src/handles.rs |
| A folder seen from outside | `App::draw_tile` | src/folderview.rs |
| Something on a canvas, also one seen from outside | `App::draw_unit` | src/folderview.rs |
| Card with colours | `App::draw_palette` | src/palette.rs |
| Ground behind the things on a canvas | `App::draw_plate` | src/folderview.rs |
| Message with buttons in the corner | `Card` | src/update/mod.rs, view.rs |
