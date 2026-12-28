//! The one list of what the app can do and which key does it.
//!
//! The rules are Create's: one key per action and never two, except that X and Delete both delete.
//! A plain key is the same verb as in Create (G move, S scale, R rotate, X delete, F focus, Num / solo).
//! Rare actions have no key: they live in search (Ctrl+Space) and the right-click menu.

use egui::{Key, Modifiers};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Action {
    New,
    Open,
    Save,
    SaveAs,
    Import,
    Undo,
    Redo,
    Cut,
    Copy,
    CopyImage,
    CopyFile,
    CopyOutlines,
    CopyPlain,
    CopyInk,
    Paste,
    SelectAll,
    SelectVectors,
    Delete,
    Duplicate,
    Move,
    Scale,
    Rotate,
    ResetScale,
    ResetRotation,
    MirrorX,
    MirrorY,
    Crop,
    ResetCrop,
    Group,
    Fold,
    Ungroup,
    OpenFolder,
    MoveOut,
    Arrange,
    SameHeight,
    Front,
    Back,
    /// The things that can be added, at the pointer.
    AddMenu,
    /// A card, the first kind of note there was.
    Note,
    AddSticky,
    AddText,
    AddPin,
    /// In the note that is selected.
    WriteNote,
    Draw,
    Erase,
    HideInk,
    ClearInk,
    /// Delete the history: the drawing stays, or goes too.
    WipeKeep,
    WipeAll,
    AddTaskList,
    /// In the list that is selected.
    AddTask,
    /// About the picture that is selected.
    TaskAbout,
    TickTask,
    GoToPicture,
    UnlinkPicture,
    RemoveTask,
    /// Those that are done, or show them again.
    HideDone,
    ClearDone,
    AddCalendar,
    EventAbout,
    WriteEvent,
    RemoveEvent,
    Today,
    PickColors,
    RemoveColor,
    /// An empty frame.
    AddFence,
    /// A frame around what is selected.
    Enclose,
    TakeOut,
    SelectInside,
    DeleteInside,
    Rename,
    Focus,
    FrameAll,
    Zoom1,
    Zoom2,
    Zoom4,
    Zoom8,
    Solo,
    Play,
    /// The one before: a frame of a video, else another item.
    FrameBack,
    FrameOn,
    NudgeLeft,
    NudgeRight,
    NudgeUp,
    NudgeDown,
    NudgeLeft10,
    NudgeRight10,
    NudgeUp10,
    NudgeDown10,
    Search,
    Panel,
    Maximize,
    FitWindow,
    OnTop,
    Opacity,
    CleanView,
    ClickThrough,
    Theme,
    Keys,
    Reveal,
    Relink,
    OpenLink,
    Updates,
    Performance,
}
use Action::*;

pub struct Command {
    pub action: Action,
    /// Stored in the settings; never changes.
    pub id: &'static str,
    pub name: &'static str,
    pub key: &'static str,
    pub also: &'static str,
    /// Needs something selected.
    pub selection: bool,
}

const fn c(action: Action, id: &'static str, name: &'static str, key: &'static str, also: &'static str, selection: bool) -> Command {
    Command { action, id, name, key, also, selection }
}

pub const COMMANDS: &[Command] = &[
    c(Search, "search", "Search", "Ctrl+Space", "find command", false),
    c(Focus, "focus", "Focus selection", "F", "zoom frame fit; F F = everything", false),
    c(FrameAll, "frame_all", "Focus everything", "", "zoom fit all", false),
    c(Zoom1, "zoom_1", "Zoom 100%", "1", "actual size", false),
    c(Zoom2, "zoom_2", "Zoom 200%", "2", "", false),
    c(Zoom4, "zoom_4", "Zoom 400%", "4", "", false),
    c(Zoom8, "zoom_8", "Zoom 800%", "8", "", false),
    c(Solo, "solo", "Solo selection", "Slash", "isolate hide others", false),
    c(Move, "move", "Move", "M", "grab", true),
    c(Scale, "scale", "Scale", "S", "size resize", true),
    c(Rotate, "rotate", "Rotate", "R", "turn", true),
    c(Crop, "crop", "Crop", "C", "cut trim", true),
    c(Duplicate, "duplicate", "Duplicate and move", "Shift+D", "copy", true),
    c(Delete, "delete", "Delete", "X", "remove", true),
    c(Undo, "undo", "Undo", "Ctrl+Z", "", false),
    c(Redo, "redo", "Redo", "Ctrl+Shift+Z", "", false),
    c(Copy, "copy", "Copy", "Ctrl+C", "vector svg pdf photoshop illustrator", true),
    c(CopyImage, "copy_image", "Copy as image", "", "png bitmap pixels photoshop", true),
    c(CopyFile, "copy_file", "Copy as file", "", "original explorer", true),
    c(CopyOutlines, "copy_outlines", "Copy with text as outlines", "", "svg vector font curves paths", true),
    c(CopyPlain, "copy_plain", "Copy without the drawing", "", "original clean pen ink", true),
    c(CopyInk, "copy_ink", "Copy only the drawing", "", "pen ink overlay transparent", true),
    c(Cut, "cut", "Cut", "Ctrl+X", "", true),
    c(Paste, "paste", "Paste", "Ctrl+V", "", false),
    c(SelectAll, "select_all", "Select all", "Ctrl+Shift+A", "", false),
    c(SelectVectors, "select_vectors", "Select all vector files", "", "svg pdf ai", false),
    c(Group, "tie", "Group", "G", "together join", true),
    c(Fold, "fold", "Put in a folder", "Ctrl+G", "group folder", true),
    c(Ungroup, "ungroup", "Ungroup", "Ctrl+Alt+G", "group folder dissolve", true),
    c(MoveOut, "move_out", "Move out of folder", "", "take up parent", true),
    c(OpenFolder, "open_folder", "Open folder", "", "go into enter", true),
    c(Arrange, "arrange", "Arrange in rows", "", "tidy pack grid align layout", false),
    c(SameHeight, "same_height", "Arrange at the same height", "", "tidy rows size normalize equal", true),
    c(Front, "front", "Bring to front", "", "order above", true),
    c(Back, "back", "Send to back", "", "order below", true),
    c(MirrorX, "mirror_x", "Mirror left and right", "", "flip horizontal", true),
    c(MirrorY, "mirror_y", "Mirror up and down", "", "flip vertical", true),
    c(ResetScale, "reset_scale", "Reset scale", "Alt+S", "size", true),
    c(ResetRotation, "reset_rotation", "Reset rotation", "Alt+R", "straight", true),
    c(ResetCrop, "reset_crop", "Reset crop", "", "uncrop", true),
    c(AddMenu, "add", "Add", "Ctrl+A", "new insert create note card sticky text pin task palette", false),
    c(Note, "note", "Add card", "T", "note title text write", false),
    c(AddSticky, "sticky", "Add sticky", "", "note post-it paper colour color", false),
    c(AddText, "text", "Add text", "", "note label letters heading write", false),
    c(AddPin, "pin", "Add pin", "", "note comment spot marker photo annotate", false),
    c(WriteNote, "write_note", "Write in the note", "", "edit text", true),
    c(Draw, "draw", "Draw", "B", "pen brush pencil paint sketch annotate ink", false),
    c(Erase, "erase", "Erase", "E", "eraser rubber pen ink", false),
    c(HideInk, "hide_ink", "Hide or show drawing", "", "pen ink visible", true),
    c(ClearInk, "clear_ink", "Clear drawing", "", "pen ink empty remove", true),
    c(WipeKeep, "wipe_keep", "Delete history, keep the drawing", "", "pen ink steps flatten", true),
    c(WipeAll, "wipe_all", "Delete drawing and history", "", "pen ink steps remove", true),
    c(AddTaskList, "task_list", "Add task list", "Shift+T", "todo checklist progress", false),
    c(AddTask, "add_task", "Add task or event", "Enter", "todo checklist calendar", true),
    c(TaskAbout, "task_about", "Add a task about this photo", "", "todo checklist link picture", true),
    c(TickTask, "tick_task", "Mark task as done", "", "todo check complete finish", true),
    c(GoToPicture, "go_to_picture", "Go to the photo", "", "task link", true),
    c(UnlinkPicture, "unlink_picture", "Remove photo link", "", "task picture", true),
    c(RemoveTask, "remove_task", "Delete task", "", "remove todo", true),
    c(HideDone, "hide_done", "Hide or show completed tasks", "", "todo checklist finished", true),
    c(ClearDone, "clear_done", "Clear completed tasks", "", "todo checklist finished remove delete", true),
    c(AddCalendar, "calendar", "Add calendar", "", "month dates plan schedule events", false),
    c(EventAbout, "event_about", "Add an event about this photo", "", "calendar date link picture", true),
    c(WriteEvent, "write_event", "Write in event", "", "calendar text", true),
    c(RemoveEvent, "remove_event", "Delete event", "", "calendar remove", true),
    c(Today, "today", "Go to today", "", "calendar month date now", true),
    c(PickColors, "pick_colors", "Pick colors", "I", "dropper eyedropper palette hex colour swatch", false),
    c(RemoveColor, "remove_color", "Remove color", "", "palette swatch colour", true),
    c(AddFence, "add_fence", "Add frame", "", "box border section area group", false),
    c(Enclose, "enclose", "Frame selection", "", "box border section area group around", true),
    c(TakeOut, "take_out", "Take out of frame", "", "remove leave", true),
    c(SelectInside, "select_inside", "Select contents of frame", "", "inside", true),
    c(DeleteInside, "delete_inside", "Delete frame with contents", "", "remove", true),
    c(Rename, "rename", "Rename", "F2", "name", true),
    c(Play, "play", "Play / pause", "Space", "video gif stop", false),
    c(FrameBack, "frame_back", "Previous frame or item", "ArrowLeft", "video step back before", false),
    c(FrameOn, "frame_on", "Next frame or item", "ArrowRight", "video step forward", false),
    c(NudgeLeft, "nudge_left", "Nudge left", "Alt+ArrowLeft", "", true),
    c(NudgeRight, "nudge_right", "Nudge right", "Alt+ArrowRight", "", true),
    c(NudgeUp, "nudge_up", "Nudge up", "Alt+ArrowUp", "", true),
    c(NudgeDown, "nudge_down", "Nudge down", "Alt+ArrowDown", "", true),
    c(NudgeLeft10, "nudge_left_10", "Nudge left ten", "Alt+Shift+ArrowLeft", "", true),
    c(NudgeRight10, "nudge_right_10", "Nudge right ten", "Alt+Shift+ArrowRight", "", true),
    c(NudgeUp10, "nudge_up_10", "Nudge up ten", "Alt+Shift+ArrowUp", "", true),
    c(NudgeDown10, "nudge_down_10", "Nudge down ten", "Alt+Shift+ArrowDown", "", true),
    c(Panel, "panel", "Media panel", "N", "library side list vector", false),
    c(Maximize, "maximize", "Maximize window", "Tab", "full screen back", false),
    c(FitWindow, "fit_window", "Fit window to selection", "", "shrink resize picture borderless", true),
    c(CleanView, "clean_view", "Clean view", "", "hide interface bar frame present", false),
    c(Opacity, "opacity", "Window opacity", "", "transparent see through alpha", false),
    c(OnTop, "on_top", "Always on top", "", "pin float", false),
    c(ClickThrough, "click_through", "Click-through", "", "overlay ghost mouse", false),
    c(New, "new", "New board", "Ctrl+N", "", false),
    c(Open, "open", "Open board", "Ctrl+O", "load", false),
    c(Save, "save", "Save", "Ctrl+S", "", false),
    c(SaveAs, "save_as", "Save as", "Ctrl+Shift+S", "folder move", false),
    c(Import, "import", "Add files", "Ctrl+I", "import image video vector", false),
    c(Reveal, "reveal", "Show file in Explorer", "", "folder original", true),
    c(Relink, "relink", "Find missing file", "", "video moved locate link", true),
    c(OpenLink, "open_link", "Open source link", "", "web url browser page", true),
    c(Theme, "theme", "Light or dark", "", "theme mode appearance", false),
    c(Keys, "keys", "Keyboard shortcuts", "", "hotkeys settings keymap", false),
    c(Updates, "updates", "Updates", "", "version new channel stable experimental upgrade", false),
    c(Performance, "performance", "Performance numbers", "", "fps memory debug", false),
];

pub fn command(a: Action) -> &'static Command {
    COMMANDS.iter().find(|c| c.action == a).unwrap_or(&COMMANDS[0])
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Chord {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

impl Chord {
    pub fn new(m: Modifiers, key: Key) -> Self {
        Self { ctrl: m.command || m.ctrl, shift: m.shift, alt: m.alt, key }
    }
    pub fn parse(text: &str) -> Option<Self> {
        let mut out = Self { ctrl: false, shift: false, alt: false, key: Key::A };
        let mut parts = text.split('+').rev();
        out.key = key_named(parts.next().filter(|k| !k.is_empty())?)?;
        for m in parts {
            match m {
                "Ctrl" => out.ctrl = true,
                "Shift" => out.shift = true,
                "Alt" => out.alt = true,
                _ => return None,
            }
        }
        Some(out)
    }
    /// As stored.
    pub fn text(self) -> String {
        let mut s = String::new();
        for (on, name) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if on {
                s.push_str(name);
            }
        }
        s + &format!("{:?}", self.key)
    }
    /// As shown.
    pub fn label(self) -> String {
        let mut s = self.text();
        let digit = format!("Num{}", self.key.name());
        let pad = format!("Num {}", self.key.name());
        for (from, to) in [("Slash", "Num /"), ("ArrowLeft", "Left"), ("ArrowRight", "Right"), ("ArrowUp", "Up"), ("ArrowDown", "Down"), (digit.as_str(), pad.as_str())] {
            if s.ends_with(from) {
                s = s.replace(from, to);
                break;
            }
        }
        s
    }
}

pub fn of_number_pad(key: Key) -> bool {
    use Key::*;
    matches!(key, Num0 | Num1 | Num2 | Num3 | Num4 | Num5 | Num6 | Num7 | Num8 | Num9 | Slash)
}

fn key_named(name: &str) -> Option<Key> {
    Key::ALL.iter().copied().find(|k| format!("{k:?}") == name).or_else(|| Key::from_name(name))
}

/// The keys as they are now: the defaults with the user's own changes.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Overrides(pub HashMap<String, String>);

pub struct Keymap {
    keys: HashMap<Chord, Action>,
}

impl Keymap {
    pub fn new(own: &Overrides) -> Self {
        let mut keys = HashMap::new();
        for c in COMMANDS {
            let text = own.0.get(c.id).map_or(c.key, String::as_str);
            if let Some(chord) = Chord::parse(text) {
                keys.entry(chord).or_insert(c.action);
            }
        }
        // the one exception to "one key per action": both are muscle memory
        keys.entry(Chord { ctrl: false, shift: false, alt: false, key: Key::Delete }).or_insert(Delete);
        Self { keys }
    }
    pub fn action(&self, chord: Chord) -> Option<Action> {
        self.keys.get(&chord).copied()
    }
    /// What a key press means. Digits and "/" are the ones on the number pad. Only what the key writes counts,
    /// not its place: "-" on a Norwegian keyboard lies where "/" is elsewhere.
    pub fn pressed(&self, m: Modifiers, key: Key, number_pad: bool) -> Option<Action> {
        if !number_pad && of_number_pad(key) { None } else { self.action(Chord::new(m, key)) }
    }
    pub fn key_of(&self, a: Action) -> Option<Chord> {
        let extra = Chord { ctrl: false, shift: false, alt: false, key: Key::Delete };
        self.keys.iter().filter(|(_, x)| **x == a).map(|(c, _)| *c).min_by_key(|c| *c == extra)
    }
    pub fn label(&self, a: Action) -> String {
        match self.key_of(a) {
            Some(c) => c.label(),
            // the focus key twice
            None if a == Action::FrameAll => self.key_of(Action::Focus).map(|c| format!("{0} {0}", c.label())).unwrap_or_default(),
            None => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn one_key_per_action_and_no_key_twice() {
        let mut seen = HashSet::new();
        for c in COMMANDS.iter().filter(|c| !c.key.is_empty()) {
            let chord = Chord::parse(c.key).unwrap_or_else(|| panic!("{} has a key that does not exist", c.id));
            assert!(seen.insert(chord), "{} shares its key", c.id);
            assert_eq!(Chord::parse(&chord.text()), Some(chord), "{} survives being stored", c.id);
        }
        let ids: HashSet<_> = COMMANDS.iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), COMMANDS.len());
    }

    #[test]
    fn digits_are_those_on_the_number_pad_and_minus_is_not_a_slash() {
        let map = Keymap::new(&Overrides::default());
        assert_eq!(map.pressed(Modifiers::NONE, Key::Num2, true), Some(Zoom2));
        assert_eq!(map.pressed(Modifiers::NONE, Key::Num2, false), None);
        assert_eq!(map.pressed(Modifiers::NONE, Key::Minus, false), None);
        assert_eq!(map.label(Zoom2), "Num 2");
        assert_eq!(map.label(Solo), "Num /");
    }

    #[test]
    fn own_keys_replace_the_default() {
        let map = Keymap::new(&Overrides([("move".to_string(), "Ctrl+M".to_string()), ("note".to_string(), String::new())].into()));
        assert_eq!(map.label(Move), "Ctrl+M");
        assert_eq!(map.action(Chord::parse("M").unwrap()), None);
        assert_eq!(map.label(Note), "");
        assert_eq!(map.label(Delete), "X");
    }
}
