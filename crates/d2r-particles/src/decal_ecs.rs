//! Pack ECS decals (`DecalDefinitionComponent`) into 112-byte records.
//!
//! The 16 definition properties in accessor order are
//! `diffuseMap`, `normalMap`, `ormMap`, `edgeFade`, `heightFade`, `weight`,
//! `thresholdValue`, `thresholdHardness`, `emissiveIntensity`, `emissiveFocus`,
//! `lightMask`, `applyToAlbedo`, `applyToNormal`, `applyToOcclusion`,
//! `applyToRoughness` and `applyToMetalness`.
//!
//! - Construction requests textures with flags 0x60 | the five ApplyTo bits and paths
//!   {diffuseMap, ormMap, normalMap, none} (`DecalTextures::request`, the same slot recipe as the particle path);
//!   local scale 1, 1, 1; angles 0, 0; scalar and lightMask copies; channel byte = ApplyTo AND its id != 0xffff;
//!   quality byte 1. `DecalPlatformTierComponent.visibilityTier` replaces the quality byte unless it is 0xFF or
//!   missing.
//! - Packing combines an admitted decal with its entity transform W and the captured view V.
//!   quality admission `i8(quality) > threshold` rejects; P = L x W, M = P x V, the first three columns of
//!   inverse(M) at +00..+2F; Q255 bytes +30 edgeFade, +34 / +35 threshold, +36 heightFade; signed angle bytes
//!   +31 / +32 (0 when equal); emissive +3C / +3D when intensity > 0; flags +3E; normalized direction rows of W x V
//!   at +40 / +50; low 16 bits of the eight ids at +60.
//! - Unlike the particle body, flag 0x40 is `thresholdValue > 0` and flag 0x80 is `emissiveIntensity > 0`; neither
//!   checks a slot. Packing ignores `weight` and `lightMask`.
//! HOST POLICY: the six bytes the pack never writes (+33, +37..+3B) stay zero (the allocator's zero of the particle
//! path; no original value is claimed). UNRESOLVED: which settings row is the quality byte (`QUALITY_SETTING_HOST`
//! takes the top tier), the partition producer that selects the per-frame candidates (the caller's admission), and
//! the angle byte order (here `angles[0]` goes to +31 and `angles[1]` to +32). The constructor sets both angles
//! to zero, so preset decals never reach the unequal-angle branch.
use crate::decal::{Mat4, clamp_src, compose, cvtt_byte, inverse, mul_rows, norm4, q255};
use crate::decal_slots::{DecalPaths, DecalTextures};

pub const NO_ID: u32 = 0xffff;

/// HOST POLICY: the quality settings byte the pack maps to its threshold. 4 is the top state (threshold 3). Which
/// settings row the original reads is UNRESOLVED.
pub const QUALITY_SETTING_HOST: u8 = 4;

/// Settings byte -> admission threshold (SOURCE: 1/2/3/4 -> 0/1/2/3, anything else 0).
pub fn quality_threshold(setting: u8) -> i8 {
    match setting {
        1..=4 => setting as i8 - 1,
        _ => 0,
    }
}

/// The definition fields the runtime record takes (the 16 named properties of `DecalDefinitionComponent`).
#[derive(Clone, Debug, PartialEq)]
pub struct DecalDefinition {
    pub diffuse_map: String,
    pub normal_map: String,
    pub orm_map: String,
    pub edge_fade: f32,
    pub height_fade: f32,
    pub weight: f32,
    /// Albedo, Normal, Occlusion, Roughness, Metalness.
    pub apply_to: [bool; 5],
    pub threshold_value: f32,
    pub threshold_hardness: f32,
    pub emissive_intensity: f32,
    pub emissive_focus: f32,
    pub light_mask: u32,
}

impl DecalDefinition {
    /// Typed read of the preset JSON component. Missing fields keep the factory's empty string / zero (SOURCE:
    /// the factory initializes owned strings empty and scalars / flags zero before the typed deserialize).
    pub fn from_json(c: &serde_json::Value) -> Self {
        let s = |k: &str| c[k].as_str().unwrap_or_default().to_owned();
        let f = |k: &str| c[k].as_f64().unwrap_or(0.0) as f32;
        let b = |k: &str| c[k].as_bool().unwrap_or(false);
        Self {
            diffuse_map: s("diffuseMap"),
            normal_map: s("normalMap"),
            orm_map: s("ormMap"),
            edge_fade: f("edgeFade"),
            height_fade: f("heightFade"),
            weight: f("weight"),
            apply_to: ["applyToAlbedo", "applyToNormal", "applyToOcclusion", "applyToRoughness", "applyToMetalness"].map(b),
            threshold_value: f("thresholdValue"),
            threshold_hardness: f("thresholdHardness"),
            emissive_intensity: f("emissiveIntensity"),
            emissive_focus: f("emissiveFocus"),
            light_mask: c["lightMask"].as_u64().unwrap_or(0) as u32,
        }
    }

    /// The constructor's texture description: paths {diffuse, orm, normal, none}, flags 0x60 | ApplyTo bits.
    pub fn request(&self) -> (DecalPaths, u8) {
        let p = |s: &String| (!s.is_empty()).then(|| s.clone());
        let paths = DecalPaths { diffuse: p(&self.diffuse_map), normal: p(&self.normal_map), orm: p(&self.orm_map), extra: None };
        (paths, DecalTextures::definition_flags(self.apply_to))
    }
}

/// Runtime decal inputs for admission and packing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EcsDecal {
    /// Texture IDs in order of RGB, A, NRM, ORM.A, ORM.R, ORM.G, ORM.B and misc R.
    pub ids: [u32; 8],
    /// Local scale along the three axes.
    pub scale: [f32; 3],
    pub edge_fade: f32,
    pub height_fade: f32,
    /// Equal angles disable angle fading.
    pub angles: [f32; 2],
    pub weight: f32,
    /// Channel enables for albedo, normal, occlusion, roughness and metalness.
    pub channels: [bool; 5],
    pub threshold: [f32; 2],
    pub emissive: [f32; 2],
    pub light_mask: u32,
    /// Signed quality tier for admission.
    pub quality: i8,
}

/// Channel enables index RGB, NRM, ORM.R, ORM.G and ORM.B in the texture ID array.
const CHANNEL_IDS: [usize; 5] = [0, 2, 4, 5, 6];

impl EcsDecal {
    /// The definition constructor with the ids of its texture request and the entity's optional
    /// `DecalPlatformTierComponent.visibilityTier`.
    pub fn construct(def: &DecalDefinition, ids: [u32; 8], visibility_tier: Option<u8>) -> Self {
        let channels = std::array::from_fn(|i| def.apply_to[i] && ids[CHANNEL_IDS[i]] != NO_ID);
        Self {
            ids,
            scale: [1.0; 3],
            edge_fade: def.edge_fade,
            height_fade: def.height_fade,
            angles: [0.0; 2],
            weight: def.weight,
            channels,
            threshold: [def.threshold_value, def.threshold_hardness],
            emissive: [def.emissive_intensity, def.emissive_focus],
            light_mask: def.light_mask,
            quality: match visibility_tier {
                Some(t) if t != 0xff => t as i8,
                _ => 1,
            },
        }
    }

    /// The pack's admission: quality and the enabled-channel id guard (full 32-bit compare with 0xffff).
    pub fn admitted(&self, threshold: i8) -> bool {
        self.quality <= threshold && (0..5).all(|i| !self.channels[i] || self.ids[CHANNEL_IDS[i]] != NO_ID)
    }
}

fn signed(v: f32) -> u8 {
    cvtt_byte(clamp_src(v, -1.0, 1.0) * 127.0)
}

/// Direction row: lanes ((r.y * V1) + (r.x * V0)) + (r.z * V2), r.w and the view translation ignored, then the
/// four-lane normalization (SOURCE order).
fn direction(r: &[f32; 4], v: &Mat4) -> [f32; 4] {
    norm4(std::array::from_fn(|c| (r[1] * v[1][c] + r[0] * v[0][c]) + r[2] * v[2][c]))
}

/// Pack an admitted decal using the entity world transform `w` and captured view `v`.
/// The view plays the same role as the attachment matrix in the particle path.
pub fn pack_ecs(d: &EcsDecal, w: &Mat4, v: &Mat4) -> [u8; 112] {
    let mut rec = [0u8; 112];
    let mut flags: u16 = 0;
    if d.angles[0] == d.angles[1] {
        rec[0x31] = 0;
        rec[0x32] = 0;
    } else {
        rec[0x31] = signed(d.angles[0]);
        rec[0x32] = signed(d.angles[1]);
        flags |= 1;
    }
    for (i, on) in d.channels.iter().enumerate() {
        if *on {
            flags |= 2 << i;
        }
    }
    if d.threshold[0] > 0.0 {
        flags |= 0x40;
    }
    if d.emissive[0] > 0.0 {
        rec[0x3c] = q255(((d.emissive[0].ln() / 10.0f32.ln()) - 2.0) * 0.25);
        rec[0x3d] = q255(d.emissive[1] * 0.125);
        flags |= 0x80;
    }
    rec[0x30] = q255(d.edge_fade);
    rec[0x34] = q255(d.threshold[0]);
    rec[0x35] = q255(d.threshold[1]);
    rec[0x36] = q255(d.height_fade);
    rec[0x3e..0x40].copy_from_slice(&flags.to_le_bytes());
    for (k, id) in d.ids.iter().enumerate() {
        rec[0x60 + 2 * k..0x62 + 2 * k].copy_from_slice(&(*id as u16).to_le_bytes());
    }
    for (at, row) in [(0x40, &w[0]), (0x50, &w[1])] {
        for (c, x) in direction(row, v).iter().enumerate() {
            rec[at + 4 * c..at + 4 * c + 4].copy_from_slice(&x.to_le_bytes());
        }
    }
    let [sx, sy, sz] = d.scale;
    let l = compose([0.0; 4], [0.0, 0.0, 0.0, 1.0], [sx, sy, sz, 1.0]);
    let m = mul_rows(&mul_rows(&l, w), v);
    let inv = inverse(&m);
    for row in 0..3 {
        for c in 0..4 {
            let at = row * 16 + c * 4;
            rec[at..at + 4].copy_from_slice(&inv[c * 4 + row].to_le_bytes());
        }
    }
    rec
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decal::IDENTITY;

    fn dirt() -> serde_json::Value {
        serde_json::json!({"type":"DecalDefinitionComponent","name":"dirt_mound01_DecalDefinition",
            "diffuseMap":"data/hd/env/texture/global/decal/act2/outdoors/dirt_mound01_ALB.texture",
            "normalMap":"data/hd/env/texture/global/decal/act2/outdoors/dirt_mound01_NRM.texture",
            "ormMap":"data/hd/env/texture/global/decal/act2/outdoors/dirt_mound01_ORM.texture",
            "edgeFade":0.0,"heightFade":0.1,"weight":1.0,"applyToAlbedo":true,"applyToNormal":true,"applyToOcclusion":true,
            "applyToRoughness":true,"applyToMetalness":true,"thresholdValue":0.0,"thresholdHardness":0.358,
            "emissiveIntensity":0.0,"emissiveFocus":1.0,"lightMask":16})
    }

    #[test]
    fn quality_mapping_and_tier() {
        assert_eq!([0, 1, 2, 3, 4, 5].map(quality_threshold), [0, 0, 1, 2, 3, 0]);
        let def = DecalDefinition::from_json(&dirt());
        let ids = [0, 1, 0, 2, 3, 4, 5, NO_ID];
        let d = EcsDecal::construct(&def, ids, None);
        assert_eq!(d.quality, 1);
        assert!(d.admitted(quality_threshold(QUALITY_SETTING_HOST)));
        assert!(!d.admitted(quality_threshold(1)), "quality 1 > threshold 0");
        assert_eq!(EcsDecal::construct(&def, ids, Some(0xff)).quality, 1);
        assert_eq!(EcsDecal::construct(&def, ids, Some(0xfe)).quality, -2, "signed i8, admitted at any setting");
        assert!(EcsDecal::construct(&def, ids, Some(0xfe)).admitted(0));
    }

    #[test]
    fn definition_request_and_channels() {
        let def = DecalDefinition::from_json(&dirt());
        assert_eq!((def.edge_fade, def.height_fade, def.threshold_hardness, def.light_mask), (0.0, 0.1, 0.358, 16));
        let (paths, flags) = def.request();
        assert_eq!(flags, 0x7f);
        assert!(paths.extra.is_none() && paths.orm.as_deref().unwrap().ends_with("dirt_mound01_ORM.texture"));
        let mut tex = DecalTextures::new();
        let ids = tex.request(&paths, flags);
        assert!(ids[..7].iter().all(|i| *i != NO_ID) && ids[7] == NO_ID);
        // A missing normal path leaves NRM 0xffff and clears that channel byte.
        let mut no_nrm = def.clone();
        no_nrm.normal_map.clear();
        let (p2, f2) = no_nrm.request();
        let ids2 = tex.request(&p2, f2);
        assert_eq!(ids2[2], NO_ID);
        assert_eq!(EcsDecal::construct(&no_nrm, ids2, None).channels, [true, false, true, true, true]);
    }

    #[test]
    fn pack_bytes_follow_the_contract() {
        let def = DecalDefinition::from_json(&dirt());
        let ids = [7, 1, 3, 2, 4, 5, 6, NO_ID];
        let d = EcsDecal::construct(&def, ids, None);
        // Entity: scale (13.58, 5, 13.58) at (52, -1.63, 161.44), identity rotation; view identity.
        let w: Mat4 = [[13.58337, 0., 0., 0.], [0., 5., 0., 0.], [0., 0., 13.58337, 0.], [52., -1.631_448_3, 161.4425, 1.]];
        let rec = pack_ecs(&d, &w, &IDENTITY);
        assert_eq!(u16::from_le_bytes([rec[0x3e], rec[0x3f]]), 0x3e, "five channels, no angle / threshold / emissive");
        assert_eq!((rec[0x30], rec[0x31], rec[0x32], rec[0x34], rec[0x35], rec[0x36]), (0, 0, 0, 0, 91, 25));
        assert_eq!((rec[0x3c], rec[0x3d]), (0, 0));
        assert!(rec[0x33] == 0 && rec[0x37..0x3c].iter().all(|b| *b == 0));
        let f = |at: usize| f32::from_le_bytes(rec[at..at + 4].try_into().unwrap());
        assert_eq!([f(0x40), f(0x44), f(0x48), f(0x4c)], [1., 0., 0., 0.]);
        assert_eq!([f(0x50), f(0x54), f(0x58), f(0x5c)], [0., 1., 0., 0.]);
        let ids_out: Vec<u16> = (0..8).map(|k| u16::from_le_bytes([rec[0x60 + 2 * k], rec[0x61 + 2 * k]])).collect();
        assert_eq!(ids_out, [7, 1, 3, 2, 4, 5, 6, 0xffff]);
        // Rows 0..2 of inverse(W)^T: the box centre maps to the local origin, the unit box edge to +-0.5 scaled.
        let inv_row = |r: usize| [f(r * 16), f(r * 16 + 4), f(r * 16 + 8), f(r * 16 + 12)];
        let local = |p: [f32; 3]| (0..3).map(|r| { let m = inv_row(r); m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + m[3] }).collect::<Vec<_>>();
        let o = local([52., -1.631_448_3, 161.4425]);
        assert!(o.iter().all(|v| v.abs() < 1e-4), "{o:?}");
        let e = local([52. + 13.58337, -1.631_448_3 + 5., 161.4425 + 13.58337]);
        assert!(e.iter().all(|v| (v - 1.).abs() < 1e-4), "{e:?}");
        // Emissive / threshold flags need no slot (unlike the particle body).
        let mut g = d;
        g.threshold[0] = 0.5;
        g.emissive = [100.0, 4.0];
        let r2 = pack_ecs(&g, &w, &IDENTITY);
        assert_eq!(u16::from_le_bytes([r2[0x3e], r2[0x3f]]), 0x3e | 0x40 | 0x80);
        assert_eq!((r2[0x3c], r2[0x3d]), (0, 127));
    }
}
