# Notes and the Add menu

Four kinds of note, all in the app so that the owner can try them for a while; some may go again. The approved prototype
shows how they look; this is what they have to do.

## Acceptance criteria

1. Shift+A opens a menu at the pointer: Card, Sticky, Text, Pin, Task list, Calendar, Palette, Frame. Arrows, Enter and the pointer pick, Shift+A or Esc closes. What is picked hangs on the pointer, as large as it will be, until a left click puts it down exactly there; one can pan, zoom and go into folders on the way. Esc or a right click gives it up. For a palette the colors are picked first. T and Shift+T still put theirs down at once. A new kind of thing is one more line in `ADD` in src/chrome.rs.
2. Ctrl+A selects all, or the text while one is writing, where Shift+A is a capital A. T is a card, Shift+T a task list, I a palette.
3. **Card**: a first line that is its name, and text under it. As high as its text, and Shift and a side makes it wider.
4. **Sticky**: square paper in one of five colours, picked under it while it is selected. The letters fill the paper and get smaller with more text; when they are as small as they get, the paper grows. A new sticky has the colour used last.
5. **Text**: letters without a ground, readable on any picture. As wide as its lines until a side is dragged; then the text breaks there.
6. **Pin**: a number on a picture, or on the board when there is none there. As large on the screen at any zoom, but only a dot in a picture under 90 px. The pointer on it, or selecting it, shows its text. It follows its picture when that is moved, scaled, turned, cropped, copied or put in a folder, and goes when it goes. Dragging moves the pin alone, also over to another picture.
7. A note is written in as soon as it is made. Later a first click selects it and the next one writes where one clicked, as for a task list; Enter, F2 and "Write" in its menu do too. Esc is done.
8. A note without text goes away without a trace. One written empty is deleted, and undo has it back.
9. Making and writing a note is one step in the undo of the board.
10. Text pasted on the board becomes a card. Search finds a note by its text.
11. Notes from boards made before this open as cards.

## Out of scope

Bold, lists and links inside a note, colours for cards and text, answers to a pin. Calendar and frame come on their own.
A version of the app from before this can't open a board with a sticky, a text or a pin in it.
