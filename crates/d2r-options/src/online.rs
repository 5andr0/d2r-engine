//! The online game settings (character select's cog, `onlinegamesettingspanelhd.json` over
//! `SettingsPanelHD.json`, one tab `@GameCreationHD` -> `onlinegameoptionspanelhd.json`). SOURCE for the rows: the
//! installed `onlinegameoptionspanelhd.json` (realm report 17, read again by a clientui CPU test): every widget
//! sends `OptionsPanelMessage:Set<Name>`; the ids below are named after those widgets.
//!
//! | id | widget | kind |
//! |---|---|---|
//! | `online.wide_item_drop` | `WideItemDropEnabled` carousel (ItemDropSpacingLegacyHD / ItemDropSpacingResurrectedHD) | state index 0..1 |
//! | `online.max_players` | `MaxPlayers` NumericInputTextBoxWidget | 1..8 |
//! | `online.level_difference` | `LevelDifferenceEnabled` toggle | bool |
//! | `online.max_level_difference` | `MaxLevelDifference` NumericInputTextBoxWidget | 0..99 |
//! | `online.friends_join` | `AllowBnetFriendsJoin` toggle | bool |
//! | `online.private_game_security` | `PrivateGameSecurity` carousel (FriendsOnly / Public / SoloPlay) | state index 0..2 |
//! | `online.terror_zones` | `DesecratedZonesEnabled` toggle (`@TerrorZonesEnabled`) | bool |
//! | `online.offline_terror_zones` | `OfflineDesecratedZonesEnabled` toggle | bool |
//! | (`gameplay.offline_difficulty_scaling`) | `OfflineDifficultyScaling` slider | the Gameplay page's existing id |
//! | `online.tcpip_public` | `TcpipPublic` toggle (AUTHORED row, tcpip-ui) | bool, default false (private) |
//! | `online.tcpip_port` | `TcpipPort` number (AUTHORED row, tcpip-ui) | 1..65535, default 4000 |
//!
//! Defaults (HOST POLICY): max players 8, level difference off at 0, as lobby's Create Game tab starts
//! (`frontend::lobby`); the other defaults are UNRESOLVED in the game (no default in the layout) and set to the
//! game's first state / off (UNRESOLVED: the game's own defaults; check against a fresh game's Settings.json).
//! No env variable: the settings are the realm's create-game inputs.
use crate::{Def, Kind};
use serde_json::json;

/// Option ids (permanent document keys).
pub mod ids {
    pub const WIDE_ITEM_DROP: &str = "online.wide_item_drop";
    pub const MAX_PLAYERS: &str = "online.max_players";
    pub const LEVEL_DIFFERENCE: &str = "online.level_difference";
    pub const MAX_LEVEL_DIFFERENCE: &str = "online.max_level_difference";
    pub const FRIENDS_JOIN: &str = "online.friends_join";
    pub const PRIVATE_GAME_SECURITY: &str = "online.private_game_security";
    pub const TERROR_ZONES: &str = "online.terror_zones";
    pub const OFFLINE_TERROR_ZONES: &str = "online.offline_terror_zones";
    /// tcpip-ui: the hosted TCP/IP game is public (bound to every interface) or private (loopback only)
    pub const TCPIP_PUBLIC: &str = "online.tcpip_public";
    /// tcpip-ui: the TCP port of a public hosted game
    pub const TCPIP_PORT: &str = "online.tcpip_port";
}

/// The page's widget -> option id (the widget names of the installed page).
pub const WIDGETS: &[(&str, &str)] = &[
    ("WideItemDropEnabled", ids::WIDE_ITEM_DROP),
    ("MaxPlayers", ids::MAX_PLAYERS),
    ("LevelDifferenceEnabled", ids::LEVEL_DIFFERENCE),
    ("MaxLevelDifference", ids::MAX_LEVEL_DIFFERENCE),
    ("AllowBnetFriendsJoin", ids::FRIENDS_JOIN),
    ("PrivateGameSecurity", ids::PRIVATE_GAME_SECURITY),
    ("DesecratedZonesEnabled", ids::TERROR_ZONES),
    ("OfflineDesecratedZonesEnabled", ids::OFFLINE_TERROR_ZONES),
    ("OfflineDifficultyScaling", crate::gameplay::ids::OFFLINE_DIFFICULTY_SCALING),
    // tcpip-ui: authored rows (`d2r_ui::options` `tcpip_rows`), not in the installed page
    ("TcpipPublic", ids::TCPIP_PUBLIC),
    ("TcpipPort", ids::TCPIP_PORT),
];

/// The option id of a widget of the page.
pub fn id_of(widget: &str) -> Option<&'static str> {
    WIDGETS.iter().find(|(w, _)| *w == widget).map(|(_, id)| *id)
}

pub fn defs() -> Vec<Def> {
    let flag = |id, on: bool| Def { id, kind: Kind::Bool, default: json!(on), env: None };
    vec![
        Def { id: ids::WIDE_ITEM_DROP, kind: Kind::Int { min: 0, max: 1 }, default: json!(0), env: None },
        Def { id: ids::MAX_PLAYERS, kind: Kind::Int { min: 1, max: 8 }, default: json!(8), env: None },
        flag(ids::LEVEL_DIFFERENCE, false),
        Def { id: ids::MAX_LEVEL_DIFFERENCE, kind: Kind::Int { min: 0, max: 99 }, default: json!(0), env: None },
        flag(ids::FRIENDS_JOIN, false),
        Def { id: ids::PRIVATE_GAME_SECURITY, kind: Kind::Int { min: 0, max: 2 }, default: json!(0), env: None },
        flag(ids::TERROR_ZONES, false),
        flag(ids::OFFLINE_TERROR_ZONES, false),
        // tcpip-ui (user brief 2026-12-12): private by default; the game port 4000 (`d2_gs::open_game::GAME_PORT`)
        flag(ids::TCPIP_PUBLIC, false),
        Def { id: ids::TCPIP_PORT, kind: Kind::Int { min: 1, max: 65535 }, default: json!(4000), env: None },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_widget_names_a_known_option() {
        let all = crate::viewer_defs();
        for (w, id) in WIDGETS {
            assert!(all.iter().any(|d| d.id == *id), "{w} -> {id}");
        }
        assert_eq!(id_of("MaxPlayers"), Some(ids::MAX_PLAYERS));
        assert_eq!(id_of("Title"), None);
    }
}
