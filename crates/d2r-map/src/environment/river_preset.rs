//! River presets cover their original instance rectangle, not only its first room.
use super::*;

fn footprint(p: &AsmPlacement, cell: [i32; 2], act: u32, level: u32, legacy: bool) -> Result<Vec<[i32; 2]>> {
    if (act, level) != (3, 107) || legacy || p.size_tiles.is_none() {
        return Ok(vec![cell]);
    }
    let size = p.size_tiles.unwrap();
    need(size.iter().all(|&v| v > 0), "River preset sizeTiles must be positive")?;
    let origin = p.origin_tiles.map(|v| v.map(i64::from)).unwrap_or(cell.map(|v| i64::from(v) * 8));
    let first = origin.map(|v| v.div_euclid(8));
    let last = std::array::from_fn::<_, 2, _>(|i| (origin[i] + i64::from(size[i]) - 1).div_euclid(8));
    need((last[0] - first[0] + 1) * (last[1] - first[1] + 1) <= 65536, "River preset footprint outside supported plan bounds")?;
    let mut out = Vec::new();
    for z in first[1]..=last[1] {
        for x in first[0]..=last[0] {
            out.push([i32::try_from(x).map_err(bad)?, i32::try_from(z).map_err(bad)?]);
        }
    }
    Ok(out)
}

pub(super) fn cells(p: &AsmPlacement, cell: [i32; 2], act: u32, level: u32) -> Result<Vec<[i32; 2]>> {
    footprint(p, cell, act, level, std::env::var("D2R_RIVER_PRESET_AREA").as_deref() == Ok("legacy"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn river_preset_footprint_and_controls() {
        let mut p = AsmPlacement { kind: "preset".into(), cell: Some([9,21]), origin_tiles: Some([72,168]), size_tiles: Some([24,24]) };
        let got = footprint(&p, [9,21], 3, 107, false).unwrap();
        assert_eq!(got.len(), 9);
        for c in [[10,22],[11,21],[11,23]] { assert!(got.contains(&c)); }
        assert!(!got.contains(&[12,23]), "half-open right boundary");
        assert!(!got.contains(&[11,24]), "half-open bottom boundary");
        for (act,level,legacy) in [(0,1,false),(3,108,false),(3,107,true)] {
            assert_eq!(footprint(&p, [9,21], act, level, legacy).unwrap(), vec![[9,21]]);
        }
        p.origin_tiles = Some([-9,-1]); p.size_tiles = Some([9,2]);
        assert_eq!(footprint(&p, [-2,-1], 3, 107, false).unwrap(), vec![[-2,-1],[-1,-1],[-2,0],[-1,0]]);
        p.size_tiles = Some([0,24]);
        assert!(footprint(&p, [9,21], 3, 107, false).is_err());
    }
}
