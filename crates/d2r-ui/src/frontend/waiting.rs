//! The realm waits: the create queue panel and the join modal (plan step 5).
//!
//! SOURCE (installed layouts and strings, 3.3.93847 frozen host):
//! - `gamequeuepanelhd.json`: GameQueuePanel at the bottom centre (anchor x 0.5, rect -500, 1680, 1000 x 150), a
//!   `NineTileImageWidget` TooltipBackGround (`PANEL/TooltipBorder/TooltipBorder`, black at 0.80) fitted to the
//!   panel, the WaitingPrompt (`@GameQueuePrompt`) and an ElapsedTimeText without text.
//! - `joingamemodalhd.json`: JoinGameModal (anchor 0.5, 0.1; 1162 x 1507) on `PANEL\TCP_IP\TCP_IP_PanelBG`, with
//!   three children: JoinGameInputScreen (the TCP/IP address entry), WaitModal (`@strBNPleaseWait`, Cancel) and
//!   CannotConnectModal (`@strcantconnectserver`, OK).
//! - The classic Battle.net queue strings are installed: `strBNShardGameQue2` "Your position in line is: ",
//!   `CreatingGame` "Creating Game...".
//!
//! Hidden: the TCP/IP title (`OptionsText`, `@strTCPIPOptions`) and the address entry; a realm join has no address.
//!
//! HYPOTHESIS (not in the layouts):
//! - The queue prompt shows "Creating Game..." until the server sends a queue position, then
//!   `strBNShardGameQue2` with the position; `GameQueuePrompt` ("Searching for game...") is D2R's matchmaking text.
//! - The elapsed time uses H:MM:SS (no installed format; see `hms`).
//! - The queue panel has no button; Escape cancels the queued create (MCP_CANCELGAMECREATE).
//! - The wait modal's Cancel is hidden: the realm join request and the game process's D2GS logon have no client
//!   stop path yet. The modal shows from the join request until the game process reports the D2GS logon.
//! - "Cannot Connect to Server" shows when the game process ends before its D2GS logon succeeded.
//! - The NineTile background is drawn over the panel rect with `tileScale` 1 and its `backgroundColor` under it.

use super::tree::{self, Tree};
use crate::ui::Ui;
use serde_json::Value;

pub const QUEUE_FILE: &str = "gamequeuepanelhd.json";
pub const JOIN_MODAL_FILE: &str = "joingamemodalhd.json";

/// The join modal's two realm states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinModal {
    /// the join request or the game's D2GS logon is under way
    Wait,
    /// the game process ended before its D2GS logon
    CannotConnect,
}

/// The queue panel's prompt: the position once the server sent one.
pub fn queue_prompt(ui: &Ui<'_>, position: Option<u32>) -> String {
    match position {
        Some(p) => format!("{}{p}", ui.assets.text("@strBNShardGameQue2")),
        None => ui.assets.text("@CreatingGame"),
    }
}

/// Draws the create queue panel; true when Escape cancels.
pub fn draw_queue(ui: &mut Ui<'_>, tree: &Tree, elapsed_s: u32, position: Option<u32>, escape: bool) -> bool {
    let prompt = queue_prompt(ui, position);
    let elapsed = super::hms(elapsed_s);
    for n in &tree.nodes {
        match (n.kind.as_str(), n.name.as_str()) {
            ("NineTileImageWidget", _) => {
                let r = tree::rect(ui, n, [0., 0.]);
                if let Some(c) = n.fields.get("backgroundColor").and_then(Value::as_array) {
                    let c: Vec<f32> = c.iter().map(|v| v.as_f64().unwrap_or(0.) as f32).collect();
                    if c.len() == 4 {
                        ui.fill(r, [c[0], c[1], c[2], c[3]]);
                    }
                }
                if let Some(f) = n.str("filename") {
                    ui.nine_tile(f, r, n.num("tileScale").unwrap_or(1.));
                }
            }
            (_, "WaitingPrompt") => tree::label(ui, n, [0., 0.], &prompt),
            (_, "ElapsedTimeText") => tree::label(ui, n, [0., 0.], &elapsed),
            _ => tree::draw_static(ui, n, [0., 0.]),
        }
    }
    // the panel keeps the screen's clicks while the create waits
    if ui.input.pressed {
        ui.consumed = true;
    }
    escape
}

/// Draws the join modal; true when OK is clicked (or Enter) in the cannot-connect state.
pub fn draw_join(ui: &mut Ui<'_>, tree: &Tree, state: JoinModal, enter: bool) -> bool {
    let hidden: &[&str] = match state {
        JoinModal::Wait => &["OptionsText", "JoinGameInputScreen", "CannotConnectModal", "CancelButton"],
        JoinModal::CannotConnect => &["OptionsText", "JoinGameInputScreen", "WaitModal"],
    };
    let mut ok = false;
    super::walk(ui, tree, [0., 0.], hidden, |ui, _, n| match (n.kind.as_str(), n.name.as_str()) {
        ("GridImageWidget", _) => {
            if let Some(f) = n.str("filename") {
                let at = tree::origin(ui, n, [0., 0.]);
                ui.image(f, 0, at, [1.; 4]);
            }
            true
        }
        ("ButtonWidget", "OkButton") => {
            ok |= tree::button(ui, "frontend/join_modal", n, [0., 0.], true);
            true
        }
        _ => false,
    });
    if ui.input.pressed {
        ui.consumed = true;
    }
    state == JoinModal::CannotConnect && (ok || enter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frontend::testing;
    use crate::ui::UiState;

    #[test]
    fn queue_panel_and_join_modal_draw_from_the_installed_layouts() {
        let (assets, mut fonts) = testing::installed();
        let queue = Tree::load(&assets, QUEUE_FILE).expect("queue layout");
        let join = Tree::load(&assets, JOIN_MODAL_FILE).expect("join modal layout");
        let mut st = UiState::default();
        let mut prompts = Vec::new();
        let list = testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], 1920, 1080, |ui, _| {
            prompts.push(queue_prompt(ui, None));
            prompts.push(queue_prompt(ui, Some(3)));
            assert!(!draw_queue(ui, &queue, 75, Some(3), false));
        });
        assert_eq!(prompts, ["Creating Game...", "Your position in line is: 3"]);
        testing::dump("realm-queue.png", &list, &fonts, 1920, 1080);
        for (state, name) in [(JoinModal::Wait, "realm-join-wait.png"), (JoinModal::CannotConnect, "realm-join-cannot-connect.png")] {
            let list = testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], 1920, 1080, |ui, _| {
                assert!(!draw_join(ui, &join, state, false));
            });
            testing::dump(name, &list, &fonts, 1920, 1080);
        }
        // Enter closes only the cannot-connect state
        testing::frames(&assets, &mut fonts, &mut st, &[testing::idle()], 1920, 1080, |ui, _| {
            assert!(draw_join(ui, &join, JoinModal::CannotConnect, true));
            assert!(!draw_join(ui, &join, JoinModal::Wait, true));
        });
    }
}
