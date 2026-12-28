# Frame

A thin line around things that belong together, always exactly around them. The approved prototype ("Hug") shows how it
looks and feels; this is what it has to do. In the code it is a fence, see the glossary.

## Acceptance criteria

1. Select things, right-click, "Frame selection" (for one thing "Frame this"). "Frame" in the Shift+A menu makes an empty one that hangs on the pointer until a click puts it down, as large on the screen whatever the zoom. It has no key of its own.
2. The line is always around what is in it, with air: 24 units, or half the gap when others lie closer than that when it is made. It grows and shrinks at once, and glides there.
3. A frame goes away when the last thing leaves it. A new, empty one is dashed and waits for its first. Dragging the last thing out and in again in one drag changes nothing.
4. A drag takes something into the frame under the pointer, which lights up, and out of its own when the pointer is outside where that frame was. Nothing is moved aside. Esc puts everything back.
5. A click or a drag on the line, the name or the empty ground in it is about the frame, and that is everything in it. What is in it is picked by itself. A selection box takes the frame only when it is caught whole.
6. Scaling a frame scales what is in it and the air. It is never turned or cropped.
7. The name lies in the line at the top left and keeps its size on the screen. It never covers what is in the frame, and hides where it would cover something else, unless the frame is pointed at or selected. The first click selects, the next one writes; Enter and F2 write too, Esc leaves it as it was.
8. X takes the line and leaves the rest. "Delete with contents" takes it all. "Take out of frame" lays things beside it.
9. Frames do not lie in each other. Framing things from another frame moves them over; framing a frame and more makes one of it all, with the name of the old one.
10. Folders, notes, task lists and palettes lie in a frame like pictures do. What is added, pasted or dropped in a frame is in it.
11. In rows, in a folder and in a copy a frame and what is in it are one thing. "Arrange in rows" on a frame arranges what is in it.
12. Every change is one step of undo. Saved in the board.

## Out of scope

Frames in frames, colours, a size of its own, cropping, export of a frame as an artboard. A version of the app from
before this can't open a board with a frame in it.
