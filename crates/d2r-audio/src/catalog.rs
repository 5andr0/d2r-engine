//! Fixed, already-audited audio IceBolt audition selections, not runtime RNG.
//! Channel products below are diagnostic linear products, not full channel DSP.
#[derive(Debug, Clone, Copy)]
pub struct Cue {
    pub id: &'static str,
    pub path: &'static str,
    pub sha256: &'static str,
    pub pitch_percent: u32,
    pub selected_volume: u8,
    pub diagnostic_channel_product: f64,
}
impl Cue {
    pub fn diagnostic_gain(self) -> f32 {
        ((f64::from(self.selected_volume) / 255.0) * self.diagnostic_channel_product) as f32
    }
}
pub const ICE_BOLT_AUDITION: [Cue; 5] = [
    Cue {
        id: "ice-cast",
        path: "data/hd/global/sfx/skill/sorceress/sorceress_cast_cold_5_hd.flac",
        sha256: "ce591f318f7c088e309ddf40a4f0e17bdd987ec5c4f483b75257b9059e4bf0d6",
        pitch_percent: 102,
        selected_volume: 215,
        diagnostic_channel_product: 0.2649010442646576,
    },
    Cue {
        id: "ice-flight",
        path: "data/hd/global/sfx/skill/sorceress/sorceress_icebolt_1_hd.flac",
        sha256: "55bd790053e2e7a4d01f84fc8120a051ee30969f93ec1d1a28f64c95dd209ab0",
        pitch_percent: 101,
        selected_volume: 142,
        diagnostic_channel_product: 0.2649010442646576,
    },
    Cue {
        id: "ice-impact-1",
        path: "data/hd/global/sfx/combat/impact/impact_cold_1_hd.flac",
        sha256: "c8a28bf0fee0740d0ae9e139eff96cba2757fddd202c6a05398c684e8e1f0012",
        pitch_percent: 99,
        selected_volume: 226,
        diagnostic_channel_product: 0.210252094144,
    },
    Cue {
        id: "ice-impact-2",
        path: "data/hd/global/sfx/combat/impact/impact_cold_2_hd.flac",
        sha256: "cd1348e5fb07aac0dd47d159abb76da628fdc25871b6153a48d7e58e46705ddc",
        pitch_percent: 100,
        selected_volume: 247,
        diagnostic_channel_product: 0.210252094144,
    },
    Cue {
        id: "ice-impact-3",
        path: "data/hd/global/sfx/combat/impact/impact_cold_3_hd.flac",
        sha256: "1bb38d7cdc64ff90a49e74f11f123e8980c4b44ed3faa05fd71f19b6477fc83d",
        pitch_percent: 109,
        selected_volume: 252,
        diagnostic_channel_product: 0.210252094144,
    },
];
pub const ELM: Cue = Cue {
    id: "elm-initial176",
    path: "data/hd/global/sfx/ambient/event/windy_trees_loop_hd_01.flac",
    sha256: "bc1949a6320cd66ef0524c498532001c8d7cb2a5554ff0373d2e76b313d114ba",
    pitch_percent: 100,
    selected_volume: 14,
    diagnostic_channel_product: 1.0,
};
