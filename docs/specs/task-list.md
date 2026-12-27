# Task list

A card on the board with things to do and a bar for how far along they are. The approved prototype shows how it looks
and feels; this is what it has to do.

## Acceptance criteria

1. Shift+T makes a list with its corner at the pointer and one writes its name. Enter goes on to the first task. It is as large on the screen as any other, whatever the zoom.
2. A list that is not selected on its own can only be ticked. Writing, dragging tasks, "Add task", "hidden" and photo links work when it is selected, and then with one click. A first click on it, or a drag, is about the list as a thing on the board.
3. While writing: Enter splits the text into a next task (at the start: a new one above; after a task with subtasks: a subtask; on an empty subtask: out; on an empty task: done), Tab and Shift+Tab in and out, Alt+Up and Alt+Down move it with its subtasks, Ctrl+Enter ticks, Backspace at the start goes out or joins it with the one above, Up and Down go between tasks from the first and last line, Esc is done. Of the app's own keys only saving, New and Open get through, as for a note.
4. Fast typing never lands in the wrong task.
5. Ctrl+Z and Ctrl+Shift+Z while writing go one task at a time and one goes on writing. Afterwards the list is part of the board's one history.
6. Several pasted lines become tasks: `- [x]`, bullets, numbers and indentation are understood. Copy gives the same back as text.
7. A new list without a name or a task goes away without a trace when one leaves it, but not when one clicks "Add task", drags it or right-clicks it. Empty tasks go when the writing is done.
8. The bar and "3/7" count tasks that have text and no subtasks. A task with subtasks is done when they all are; ticking it ticks them all. One level of subtasks.
9. Tasks are dragged by the dots: within the list, to another list, or onto a photo to link the two. Never in between a task and its subtasks.
10. A linked task shows a small picture. The pointer on it outlines the photo, a click goes there, also into a folder. Links follow when both are copied, and are not shown when the photo is gone or on another board.
11. "Add a task about this photo" uses the list used last on this canvas, else the nearest, else a new one beside the photo.
12. Completed tasks can be hidden. One that was just ticked is seen a moment longer.
13. When the text would be under 7 px the card shows only its name, the count and a thick bar. Starting to write brings the view close enough.
14. A list is as high as what is in it. Its top stays. Lists right below it follow; pictures never do.
15. Shift and a side makes it wider (200 to 900) and the text breaks again. The text is never stretched or mirrored. A turned list is written in upright.
16. Saved in the board, also by a save in the middle of a word. A board with 300 pictures and 20 lists zooms without a visible difference.

## Out of scope

Dates, priorities, people, more than one level, tasks across boards, searching inside tasks. A version of the app from
before this can't open a board with a list in it.
