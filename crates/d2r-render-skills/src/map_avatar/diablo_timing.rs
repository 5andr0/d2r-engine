//! Classic animation records used by Diablo casts.

pub const ANIMDATA: &str = "data/global/animdata.d2";

/// One AnimData record: frames per direction, speed (256 = one frame per game frame), events (frame, flag).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipAnimData {
    pub frames: u32,
    pub speed: u32,
    pub events: Vec<(u32, u8)>,
}

/// The record named `cof` (e.g. `DIS3HTH`) of an animdata.d2 file: 256 hash blocks, each a u32 count then 160-byte
/// records (name[8], frames u32, speed u32, 144 event bytes).
pub fn read_animdata(bytes: &[u8], cof: &str) -> std::result::Result<ClipAnimData, String> {
    let mut off = 0usize;
    let u32_at = |o: usize| -> std::result::Result<u32, String> { bytes.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| "animdata.d2 truncated".to_string()) };
    for _ in 0..256 {
        let n = u32_at(off)? as usize;
        off += 4;
        for _ in 0..n {
            let rec = bytes.get(off..off + 160).ok_or("animdata.d2 truncated")?;
            let name: String = rec[..8].iter().take_while(|b| **b != 0).map(|b| *b as char).collect();
            if name.eq_ignore_ascii_case(cof) {
                let events = rec[16..160].iter().enumerate().filter(|(_, f)| **f != 0).map(|(i, f)| (i as u32, *f)).collect();
                return Ok(ClipAnimData { frames: u32_at(off + 8)?, speed: u32_at(off + 12)?, events });
            }
            off += 160;
        }
    }
    Err(format!("animdata.d2 has no {cof}"))
}

/// Game frame (25 Hz, from the mode start) on which the classic frame counter reaches `frame` at `speed`.
pub fn event_tick(frame: u32, speed: u32) -> Option<u32> {
    (speed > 0).then(|| (frame * 256).div_ceil(speed))
}

/// Stock Diablo (243) S1 uses the original non-expansion movement-rate branch.
/// Its Q8 increment uses the base monster's walk animation and the ordinary
/// unmodified monster velocity stat (75%). The HD controller instead divides
/// path velocity by 0.75 times base velocity, giving a playback rate of 1.
/// On the fixed 25 Hz monster update the client reads the preceding action tag
/// before advancing the counter. The first client missile dispatch therefore
/// belongs to the update after the one that first traversed the tagged frame.
pub fn stock_fire_nova_client_tick(bytes: &[u8], mode: &str) -> Result<u32, String> {
    if mode != "S1" {
        return Err(format!("unsupported DiabFire monster mode {mode}"));
    }
    let action = read_animdata(bytes, "DIS1HTH")?;
    let [(frame, 2)] = action.events.as_slice() else {
        return Err("DiabFire needs one S1 missile event".into());
    };
    if *frame >= action.frames {
        return Err("DiabFire missile event is outside the S1 animation".into());
    }
    let walk = read_animdata(bytes, "DIWLHTH")?;
    let increment = u64::from(walk.speed.min(i16::MAX as u32)) * 75 / 100;
    let tagged = event_tick(*frame, increment as u32).ok_or("DiabFire walk increment is zero")?;
    Ok(tagged + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records(walk_q8: u32, tag: u8) -> Vec<u8> {
        let mut bytes = 2u32.to_le_bytes().to_vec();
        for (name, speed) in [(b"DIS1HTH", 256u32), (b"DIWLHTH", walk_q8)] {
            let mut record = [0; 160];
            record[..7].copy_from_slice(name);
            record[8..12].copy_from_slice(&18u32.to_le_bytes());
            record[12..16].copy_from_slice(&speed.to_le_bytes());
            if name == b"DIS1HTH" {
                record[16 + 8] = tag;
            }
            bytes.extend(record);
        }
        bytes.resize(bytes.len() + 255 * 4, 0);
        bytes
    }

    #[test]
    fn stock_diabfire_uses_walk_increment_and_s1_missile_tag() {
        assert_eq!(stock_fire_nova_client_tick(&records(192, 2), "S1"), Ok(16));
        assert_eq!(stock_fire_nova_client_tick(&records(256, 2), "S1"), Ok(12));
        assert!(stock_fire_nova_client_tick(&records(0, 2), "S1").is_err());
        assert!(stock_fire_nova_client_tick(&records(192, 1), "S1").is_err());
        assert!(stock_fire_nova_client_tick(&records(192, 2), "SQ").is_err());
    }

    #[test]
    #[ignore = "requires D2R_EXTRACTED pointing at the installed data tree"]
    fn installed_stock_diabfire_dispatches_after_tagged_update() {
        let root = std::path::PathBuf::from(std::env::var_os("D2R_EXTRACTED").unwrap());
        let bytes = std::fs::read(root.join(ANIMDATA)).unwrap();
        assert_eq!(stock_fire_nova_client_tick(&bytes, "S1"), Ok(16));
    }
}
