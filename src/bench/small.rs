//! Everything the app can show is opened while the window goes through all sorts of sizes, down to the smallest:
//! nothing may stop the app.

use super::Bench;
use crate::app::App;
use crate::keymap::Action::{self, *};
use egui::{Event, Key, Modifiers, Rect, Vec2, ViewportCommand, pos2, vec2};

const SIZES: [Vec2; 9] = [
    vec2(960.0, 640.0),
    vec2(160.0, 120.0),
    vec2(900.0, 120.0),
    vec2(160.0, 700.0),
    vec2(239.0, 181.0),
    vec2(420.0, 260.0),
    vec2(201.0, 133.0),
    vec2(330.0, 500.0),
    vec2(160.0, 120.0),
];
/// Frames in each size: the window has changed after one or two of them.
const FRAMES: usize = 4;

const SHOWN: [Shown; 22] = [
    Shown::Run(FrameAll),
    Shown::Menu(false),
    Shown::Menu(true),
    Shown::Run(AddMenu),
    Shown::Run(Search),
    Shown::Run(Opacity),
    Shown::Run(Keys),
    Shown::Run(Updates),
    Shown::Run(Rename),
    Shown::Run(Panel),
    Shown::Run(Panel),
    Shown::Run(Performance),
    Shown::Run(Performance),
    Shown::Run(Focus),
    Shown::Run(Solo),
    Shown::Run(Crop),
    Shown::Run(Draw),
    Shown::Run(SaveAs),
    Shown::Run(Import),
    Shown::Run(Note),
    Shown::Run(AddTaskList),
    Shown::Folder,
];
#[derive(Clone, Copy, Debug)]
enum Shown {
    Run(Action),
    /// With something selected, or on the empty board.
    Menu(bool),
    Folder,
}

impl App {
    /// True when it has been through it all.
    pub fn small_check(&mut self, b: &mut Bench, area: Rect) -> bool {
        let (n, frame) = (b.small / (SIZES.len() * FRAMES), b.small % (SIZES.len() * FRAMES));
        let Some(shown) = SHOWN.get(n) else {
            b.expect(true, &format!("{} things were open in windows of {} sizes", SHOWN.len(), SIZES.len()));
            return true;
        };
        if frame == 0 {
            log::info!("small windows: {shown:?}");
            self.chrome.close();
            self.chrome.files.close();
            self.settle_gesture(false);
            let first = self.doc.board.items().iter().find(|i| i.media().is_some()).map(|i| i.id);
            self.doc.board.selection = first.into_iter().filter(|_| !matches!(shown, Shown::Menu(false))).collect();
            match *shown {
                Shown::Run(a) => self.run(a, area),
                Shown::Menu(_) => self.chrome.open_menu(area.center()),
                Shown::Folder => {
                    self.doc.board.selection.clear();
                    if let Some(f) = self.doc.board.folders().first().map(|f| f.id) {
                        self.go_in(area, f);
                    }
                }
            }
        }
        if frame.is_multiple_of(FRAMES) {
            self.ctx.send_viewport_cmd(ViewportCommand::InnerSize(SIZES[frame / FRAMES]));
        }
        // the pointer goes from corner to corner over whatever is open
        let along = |k: usize| (b.small * k % 11) as f32 / 10.0;
        b.events.push_back(Event::PointerMoved(pos2(area.min.x + area.width() * along(3), area.min.y + area.height() * along(7))));
        if frame + 1 == SIZES.len() * FRAMES {
            b.key(Key::Escape, Modifiers::NONE);
        }
        b.small += 1;
        false
    }
}
