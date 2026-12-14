//! Which classic map seed the D2R DRLG uses for a user-visible seed input.
//!
//! Evidence (D2R 3.3.93847; see wiki `Technical/D2R map seed pairing`):
//!
//! * `-seed N` launch option: the game uses `N` verbatim as the classic map seed
//!   (act seed `Init(N)` = {N, 666}). [STATIC + runtime check + matches the user's
//!   own `-seed 3101` Cold Plains automap captures]
//! * Offline characters in 3.x keep their map seed in `<character>.map`, 24 bytes:
//!   `u32 12`, `u32 count/next index`, `u32 slots[4]`. A `-seed N` game takes precedence
//!   over the stored seed and writes `N` into the next slot (count 1 -> 2). [live file
//!   write-back]
//! * WHICH slot a later game without `-seed` loads is a HYPOTHESIS: the latest written one,
//!   `slots[(count - 1) & 3]`. UNRESOLVED until a no-seed load is observed.
//! * `.d2s` header offset 171 is zero in version-105 (3.x) saves; only older saves (v96-v99)
//!   store the seed there, little-endian. feored/d2mapseed writes it big-endian.
//!   [file inspection]
//! * Difficulty does not change the Act I outdoor layout for a given seed. [CPU test]

/// Where the user's seed comes from.
#[derive(Clone, Copy, Debug)]
pub enum UserSeed<'a> {
    /// `D2R.exe -seed N`.
    CommandLine(u32),
    /// Contents of a 3.x `<character>.map` file (24 bytes), no `-seed` on the command line.
    MapFile(&'a [u8]),
    /// Contents of a pre-3.x `.d2s` (header versions 96..=99), no `-seed`.
    LegacyD2s(&'a [u8]),
}

/// How well the returned seed is established.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grade {
    /// STATIC, runtime check and matched against user automap captures.
    Proven,
    /// File layout observed; which slot the game loads is a hypothesis.
    SlotHypothesis,
    /// Classic (1.13c / D2MOO) layout, not verified on D2R.
    ClassicSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeedPairingError {
    MapFileSize(usize),
    MapFileTag(u32),
    MapFileEmpty,
    D2sTooShort(usize),
    D2sSignature,
    /// 3.x saves (version >= 100) keep the seed in `<character>.map`.
    D2sVersion(u32),
    /// Stored seed 0: the game rolls a new seed from the clock.
    ZeroSeed,
}

/// Parsed `<character>.map` (3.x offline map seed ring).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapSeedFile {
    pub count: u32,
    pub slots: [u32; 4],
}

impl MapSeedFile {
    pub fn parse(bytes: &[u8]) -> Result<Self, SeedPairingError> {
        if bytes.len() != 24 {
            return Err(SeedPairingError::MapFileSize(bytes.len()));
        }
        let w = |i: usize| u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        if w(0) != 12 {
            return Err(SeedPairingError::MapFileTag(w(0)));
        }
        Ok(Self { count: w(1), slots: [w(2), w(3), w(4), w(5)] })
    }

    /// HYPOTHESIS: the most recently written slot.
    pub fn latest(&self) -> Result<u32, SeedPairingError> {
        if self.count == 0 {
            return Err(SeedPairingError::MapFileEmpty);
        }
        Ok(self.slots[((self.count - 1) & 3) as usize])
    }
}

/// Classic map seed the outdoor DRLG starts from (`Init(seed)` = {seed, 666}).
pub fn drlg_seed_from_user_seed(input: UserSeed<'_>) -> Result<(u32, Grade), SeedPairingError> {
    let (seed, grade) = match input {
        UserSeed::CommandLine(n) => (n, Grade::Proven),
        UserSeed::MapFile(bytes) => (MapSeedFile::parse(bytes)?.latest()?, Grade::SlotHypothesis),
        UserSeed::LegacyD2s(bytes) => {
            if bytes.len() < 175 {
                return Err(SeedPairingError::D2sTooShort(bytes.len()));
            }
            if bytes[0..4] != [0x55, 0xAA, 0x55, 0xAA] {
                return Err(SeedPairingError::D2sSignature);
            }
            let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
            if !(96..=99).contains(&version) {
                return Err(SeedPairingError::D2sVersion(version));
            }
            (u32::from_le_bytes(bytes[171..175].try_into().unwrap()), Grade::ClassicSource)
        }
    };
    if seed == 0 {
        return Err(SeedPairingError::ZeroSeed);
    }
    Ok((seed, grade))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map_bytes(words: [u32; 6]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    // Throwaway offline character on the root host, before and after one `-seed 3101` game.
    const BEFORE: [u32; 6] = [0x0C, 1, 0x1C0E_95B5, 0, 0, 0];
    const AFTER: [u32; 6] = [0x0C, 2, 0x1C0E_95B5, 0x0000_0C1D, 0, 0];

    #[test]
    fn command_line_is_verbatim() {
        assert_eq!(drlg_seed_from_user_seed(UserSeed::CommandLine(3101)), Ok((3101, Grade::Proven)));
    }

    #[test]
    fn live_drlg_start_seed_vector() {
        // Observed in game memory with -seed 3101: DRLG seed = one LCG step of {3101, 666}.
        let l = 666u64 + 0x6AC6_90C5u64 * 3101;
        assert_eq!((l as u32, (l >> 32) as u32), (0x6747_A4EB, 0x50D));
    }

    #[test]
    fn map_file_write_back_ring() {
        let before = MapSeedFile::parse(&map_bytes(BEFORE)).unwrap();
        let after = MapSeedFile::parse(&map_bytes(AFTER)).unwrap();
        assert_eq!(before.latest(), Ok(0x1C0E_95B5));
        assert_eq!(after.latest(), Ok(3101));
        assert_eq!(after.slots[0], before.slots[0]);
        assert_eq!(
            drlg_seed_from_user_seed(UserSeed::MapFile(&map_bytes(AFTER))),
            Ok((3101, Grade::SlotHypothesis))
        );
    }

    #[test]
    fn map_file_rejects_bad_input() {
        assert_eq!(MapSeedFile::parse(&[0; 23]), Err(SeedPairingError::MapFileSize(23)));
        assert_eq!(MapSeedFile::parse(&map_bytes([13, 1, 5, 0, 0, 0])), Err(SeedPairingError::MapFileTag(13)));
        assert_eq!(
            drlg_seed_from_user_seed(UserSeed::MapFile(&map_bytes([12, 0, 0, 0, 0, 0]))),
            Err(SeedPairingError::MapFileEmpty)
        );
    }

    #[test]
    fn legacy_d2s_offset_171_little_endian() {
        let mut d2s = vec![0u8; 200];
        d2s[0..4].copy_from_slice(&[0x55, 0xAA, 0x55, 0xAA]);
        d2s[4..8].copy_from_slice(&96u32.to_le_bytes());
        d2s[171..175].copy_from_slice(&3101u32.to_le_bytes());
        assert_eq!(drlg_seed_from_user_seed(UserSeed::LegacyD2s(&d2s)), Ok((3101, Grade::ClassicSource)));
        // d2mapseed `--insert 3101` writes big-endian: the game would read 0x1D0C0000.
        d2s[171..175].copy_from_slice(&3101u32.to_be_bytes());
        assert_eq!(drlg_seed_from_user_seed(UserSeed::LegacyD2s(&d2s)), Ok((0x1D0C_0000, Grade::ClassicSource)));
        d2s[4..8].copy_from_slice(&105u32.to_le_bytes());
        assert_eq!(drlg_seed_from_user_seed(UserSeed::LegacyD2s(&d2s)), Err(SeedPairingError::D2sVersion(105)));
    }
}
