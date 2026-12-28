# Calendar

A card on the board with one month: events on their days, and photos in the days. The approved prototype (its version
"Month") shows how it looks and feels; this is what it has to do.

## Acceptance criteria

1. Shift+A, Calendar makes one that hangs on the pointer until a click puts it down, showing this month, as large on the screen as any other. One writes its name first. Unlike a list it stays also when nothing is written in it. It has no key of its own.
2. Weeks start on Monday, with their number on the left. Days of the month before and after are faint, today is marked. A week is as high as its events need.
3. The arrows and the name of the month (back to today) always work. Everything else needs the calendar to be selected on its own; a first click on it, or a drag, is about the calendar as a thing on the board. Which month is shown is not saved, and looking at another one is no change to the board: nothing else moves.
4. In a selected calendar a click on a day makes an event there and one writes, a click on an event or its photo writes in it. Clicking another day while writing only ends the writing. An event nobody wrote anything in goes, unless it has a photo.
5. Enter on a selected calendar makes an event today, or on the first of the month when another month is shown. "Add event" in the menu uses the day that was right-clicked.
6. An event is dragged to another day, and made longer or shorter by its ends. It never ends before it starts. One that goes on in the next week has a bar in each. Esc or the right button gives the drag up.
7. While writing: Enter and Esc are done, Alt+Left and Alt+Right move the event a day, Alt+Up and Alt+Down a week, with Shift they make it longer or shorter. The page follows. Backspace in an empty event removes it. Ctrl+Z goes a step back, and one goes on writing if the event is still there. Fast typing never lands anywhere else.
8. All that is done to an event from when one starts writing in it is one step in the board's history. So is a drag.
9. Photos dragged onto a day show there and stay where they were on the board. The day lights up, and the date is at the pointer. An event that starts that day, or lies under the pointer, and has no photo gets it; else the photo is an event of its own. This works also far away and when the calendar is not selected.
10. The photo fills the first day of its event, up to three beside each other. More than that, and those whose photo is gone from the board, have a bar that says "Photo". The pointer on such an event outlines the photo on the board. An event dragged onto a photo is linked to it and stays on its days. "Go to the photo" goes there, also into a folder. Links follow when both are copied.
11. "Add an event about this photo" uses the calendar used last on this canvas, else the nearest, else a new one beside the photo.
12. When the text would be under 7 px only the name, the month, the bars and the photos are shown. Starting to write brings the view close enough.
13. Shift and a side makes it wider (420 to 2600). The text is never stretched. What lies right below it, lists, cards and calendars, follows when it gets higher or lower because of its events; pictures never do.
14. Copy gives the name and a line for each event, "28–30 Dec: Collect references". Saved in the board.

## Out of scope

Times of the day, repeating events, reminders, Google Calendar and other calendars, colours for events, week and
timeline views, dragging an event from one calendar to another. A version of the app from before this can't open a
board with a calendar in it.
