use d2r_game::walkability::CollisionGrid;
use sha2::{Digest, Sha256};

pub(super) fn enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("D2R_WALK_PICK_TRACE").is_some_and(|v| v == "1"))
}

// The bytes belong to the same decode as the live grid. Keep them only for a
// requested trace. The joined worker carries this record alongside its grid.
pub(super) struct GridEvidence {
    pub(super) before_bmcol: Vec<u8>,
    pub(super) after_bmcw_sha256: String,
    pub(super) stamp: &'static str,
    pub(super) agreed_option_at_load: bool,
}

impl GridEvidence {
    pub(super) fn new(
        bytes: Vec<u8>,
        grid: &CollisionGrid,
        stamp: &'static str,
        agreed: bool,
    ) -> Self {
        let hash = Sha256::digest(grid.to_bmcw());
        Self {
            before_bmcol: bytes,
            after_bmcw_sha256: format!("{:x}", hash),
            stamp,
            agreed_option_at_load: agreed,
        }
    }
}
