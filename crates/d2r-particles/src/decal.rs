//! Legacy particle Decal renderer record (diablo D1, monfx decal plan).
//!
//! SOURCE: the legacy light / decal stream update writes one 112-byte record per live decal particle into the decal
//! pool. That record is uploaded verbatim as t8 (7 float4 per decal) and read by the receiver shaders (ps_terrain /
//! ps_models, gate `cb2[20].x & 16`). Evidence: STATIC, and 454 captured blood-decal states (update body
//! emulated end to end).
//!
//! The update composes scale, rotation and translation, constructs a direction basis
//! and computes the adjugate inverse. Preserve the grouping of the `f32` operations
//! without reassociation or fused multiply-add.
//!
//! Record layout written here:
//! - +00..2F: rows 0..2 of transpose(inverse(F)), F = (S x (R x T)) x A, with S = scale(DecalSize),
//!   R = direction basis, T = translation(position), A = the attachment matrix (identity in the 454 proof states).
//! - +30 EdgeFade x255, +31 / +32 cos(FadeOutAngle) / cos(FadeInAngle) x127 (0 / 0 when equal),
//!   +34 / +35 ThresholdValue / ThresholdHardness x255, +3C / +3D emissive (log10 intensity, focus / 8),
//!   +3E u16 flags (0x01 angles, 0x02..0x20 channels, 0x40 threshold, 0x80 emissive),
//!   +40 / +50 normalized rows 0 and 1 of F, +60..6F the eight u16 texture slots.
//! - +33, +36..+3B are not written by this body: they keep the allocator's zero (+36 HeightFade is an ECS-only field).
//!
//! DecalWeight is read from the stream but this update body does not use it (SOURCE); it stays unused here.
//! The cache entry (texture slots, channel bytes, emissive gate) comes from the renderer's properties:
//! [`DecalCache::from_props`].
//! UNRESOLVED (named in the decal plan, not guessed here): which space A puts the record in for the receivers (item 1,
//! HYPOTHESIS world-to-view in `map_lights`), the receiver choice per decal (item 3). Item 2 (array residency) is
//! SOURCE in `decal_slots` / `d2r-render::decal_arrays`.
//! CRT boundary: cosf / logf are the original CRT calls; Rust `f32::cos` / `f32::ln` stand in. The 454-state test is
//! the check that they agree byte for byte on captured data.

/// Stream names of the Decal renderer inputs, as the legacy update binds them (SOURCE, stream table order).
pub const DECAL_STREAMS: [&str; 8] = [
    "Decal.Direction",
    "Decal.DecalSize",
    "Decal.EdgeFade",
    "Decal.FadeInAngle",
    "Decal.FadeOutAngle",
    "Decal.DecalWeight",
    "Decal.ThresholdValue",
    "Decal.ThresholdHardness",
];
/// Emissive streams, read only when the decal cache flag bit 2 is set (SOURCE).
pub const EMISSIVE_STREAMS: [&str; 2] = ["Emissive.Emissive.Intensity", "Emissive.Emissive.Focus"];
/// A slot value of 0xffff means "no texture in this slot" (SOURCE).
pub const NO_SLOT: u32 = 0xffff;
pub const DECAL_RECORD_BYTES: usize = 112;

/// Per-particle Decal renderer inputs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecalInputs {
    /// Particle position (semantic 0).
    pub position: [f32; 3],
    pub direction: [f32; 3],
    pub size: [f32; 3],
    pub edge_fade: f32,
    /// Degrees.
    pub fade_in_angle: f32,
    /// Degrees.
    pub fade_out_angle: f32,
    /// Read, not used by the original update body.
    pub decal_weight: f32,
    pub threshold_value: f32,
    pub threshold_hardness: f32,
    /// (Intensity, Focus) when the decal cache flag bit 2 is set; the body uses 0 / 0 otherwise.
    pub emissive: Option<(f32, f32)>,
}

impl DecalInputs {
    /// Decal property reader: reads the inputs from the particle's resolved output streams as raw f32 words.
    /// `stream` returns the words of one stream ("semantic0" for the position). A missing Decal stream is an error.
    pub fn read(stream: impl Fn(&str) -> Option<Vec<u32>>, emissive: bool) -> crate::Result<Self> {
        let get = |name: &str, n: usize| -> crate::Result<Vec<f32>> {
            let words = stream(name).ok_or_else(|| crate::Error(format!("decal stream {name} missing")))?;
            if words.len() < n {
                return crate::fail(&format!("decal stream {name} has {} words, needs {n}", words.len()));
            }
            Ok(words[..n].iter().map(|w| f32::from_bits(*w)).collect())
        };
        let v3 = |name: &str| -> crate::Result<[f32; 3]> {
            let v = get(name, 3)?;
            Ok([v[0], v[1], v[2]])
        };
        let s = |name: &str| -> crate::Result<f32> { Ok(get(name, 1)?[0]) };
        Ok(Self {
            position: v3("semantic0")?,
            direction: v3(DECAL_STREAMS[0])?,
            size: v3(DECAL_STREAMS[1])?,
            edge_fade: s(DECAL_STREAMS[2])?,
            fade_in_angle: s(DECAL_STREAMS[3])?,
            fade_out_angle: s(DECAL_STREAMS[4])?,
            decal_weight: s(DECAL_STREAMS[5])?,
            threshold_value: s(DECAL_STREAMS[6])?,
            threshold_hardness: s(DECAL_STREAMS[7])?,
            emissive: if emissive { Some((s(EMISSIVE_STREAMS[0])?, s(EMISSIVE_STREAMS[1])?)) } else { None },
        })
    }
}

/// The decal cache entry's texture slots: eight u32 array indices (0xffff = none) and the five channel apply flags.
/// Slot order (SOURCE): 0 RGB, 1 alpha, 2 normal, 3 threshold, 4 occlusion, 5 roughness, 6 metalness, 7 emissive.
/// The channel flags gate slots 0, 2, 4, 5, 6 into flag bits 0x02, 0x04, 0x08, 0x10, 0x20.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecalSlots {
    pub indices: [u32; 8],
    pub channels: [bool; 5],
}

pub type Mat4 = [[f32; 4]; 4];
pub const IDENTITY: Mat4 = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [0., 0., 0., 1.]];

/// cvttss2si then a byte store: out-of-range and NaN give 0x80000000, whose low byte is 0.
pub(crate) fn cvtt_byte(x: f32) -> u8 {
    if x.is_nan() || x >= 2147483648.0 || x < -2147483648.0 { 0 } else { (x as i32) as u8 }
}
/// Clamp to `lo` if `lo > v`, keep `v` if `v <= hi` or unordered, and return `hi` otherwise.
pub(crate) fn clamp_src(v: f32, lo: f32, hi: f32) -> f32 {
    if lo > v {
        lo
    } else if v.is_nan() || v <= hi {
        v
    } else {
        hi
    }
}
pub(crate) fn q255(v: f32) -> u8 {
    cvtt_byte(clamp_src(v, 0.0, 1.0) * 255.0)
}

/// Multiply a row vector in the order `((x*B0 + y*B1) + z*B2) + w*B3`.
pub fn mul_rows(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0f32; 4]; 4];
    for (r, v) in a.iter().enumerate() {
        for c in 0..4 {
            out[r][c] = ((v[0] * b[0][c] + v[1] * b[1][c]) + v[2] * b[2][c]) + v[3] * b[3][c];
        }
    }
    out
}

/// Compose a quaternion rotation `q` with rows scaled by `s` and translation row 3 = (t.xyz, 1).
pub fn compose(t: [f32; 4], q: [f32; 4], s: [f32; 4]) -> Mat4 {
    let [x, y, z, w] = q;
    let (x2, y2, z2, w2) = (x + x, y + y, z + z, w + w);
    let (x2x, y2y, z2z) = (x2 * x, y2 * y, z2 * z);
    let a = (1.0 - y2y) - z2z;
    let b = x2 * y + w2 * z;
    let c = x2 * z - w2 * y;
    let f = x2 * y - w2 * z;
    let e = (1.0 - x2x) - z2z;
    let d = w2 * x + y2 * z;
    let g = w2 * y + x2 * z;
    let h = y2 * z - w2 * x;
    let i = (1.0 - x2x) - y2y;
    let row = |r: [f32; 4], k: f32| [k * r[0], k * r[1], k * r[2], k * r[3]];
    [row([a, b, c, 0.0], s[0]), row([f, e, d, 0.0], s[1]), row([g, h, i, 0.0], s[2]), [t[0], t[1], t[2], 1.0]]
}

/// Use right, -normalize(direction), up and (0, 0, 0, 1) as the four rows of the direction basis.
pub fn basis(d: [f32; 3]) -> Mat4 {
    let n = 1.0f32 / ((d[0] * d[0] + d[1] * d[1]) + d[2] * d[2]).sqrt();
    let (fx, fy, fz) = (-(d[0] * n), -(d[1] * n), -(d[2] * n));
    let horizontal = ((fx * fx + 0.0) + fz * fz).sqrt();
    let right = if 1e-5f64 > horizontal as f64 {
        [1.0, 0.0, 0.0]
    } else {
        let r5 = fz * fy - fz * 0.0;
        let r4 = fz * fx - fz * fx;
        let r3 = fx * 0.0 - fy * fx;
        let nr = 1.0f32 / ((r4 * r4 + r5 * r5) + r3 * r3).sqrt();
        [nr * r5, nr * r4, nr * r3]
    };
    let [rx, ry, rz] = right;
    let u4 = fz * ry - fy * rz;
    let u3 = fx * rz - fz * rx;
    let u9 = fy * rx - fx * ry;
    let nu = 1.0f32 / ((u3 * u3 + u4 * u4) + u9 * u9).sqrt();
    [[rx, ry, rz, 0.0], [fx, fy, fz, 0.0], [nu * u4, nu * u3, nu * u9, 0.0], [0.0, 0.0, 0.0, 1.0]]
}

fn xor_bits(a: f32, b: f32) -> f32 {
    f32::from_bits(a.to_bits() ^ b.to_bits())
}

/// Compute the adjugate inverse without a singularity check.
#[allow(unused_variables, clippy::all)]
pub fn inverse(m: &Mat4) -> [f32; 16] {
    let a: [f32; 16] = std::array::from_fn(|i| m[i / 4][i % 4]);
    let v0 = a[5] * a[10];
    let v1 = a[7] * a[10];
    let v2 = a[6] * a[9];
    let v3 = a[7] * a[9];
    let v4 = v0 * a[15];
    let v5 = v3 * a[14];
    let v6 = a[5] * a[11];
    let v7 = a[6] * a[11];
    let v8 = v7 * a[13];
    let v9 = v8 + v4;
    let v10 = v1 * a[13];
    let v11 = v9 + v5;
    let v12 = v2 * a[15];
    let v13 = v11 - v10;
    let v14 = v6 * a[14];
    let v15 = v13 - v12;
    let v16 = v15 - v14;
    let v17 = a[2] * a[11];
    let v18 = a[1] * a[10];
    let v19 = v18 * a[15];
    let v20 = a[3] * a[9];
    let v21 = a[2] * a[9];
    let v22 = a[3] * a[10];
    let v23 = a[1] * a[11];
    let v24 = v17 * a[13];
    let v25 = v20 * a[14];
    let v26 = v24 + v19;
    let v27 = v22 * a[13];
    let v28 = v26 + v25;
    let v29 = v21 * a[15];
    let v30 = a[2] * a[7];
    let v31 = v28 - v27;
    let v32 = a[3] * a[6];
    let v33 = v23 * a[14];
    let v34 = v31 - v29;
    let v35 = v34 - v33;
    let v36 = a[1] * a[6];
    let v37 = xor_bits(v35, -0.0f32);
    let v38 = xor_bits(a[2], -0.0f32);
    let v39 = xor_bits(a[2], -0.0f32);
    let v40 = xor_bits(a[2], -0.0f32);
    let v41 = a[2] * a[5];
    let v42 = a[3] * a[5];
    let v43 = v36 * a[15];
    let v44 = v42 * a[14];
    let v45 = v30 * a[13];
    let v46 = a[1] * a[7];
    let v47 = v45 + v43;
    let v48 = v32 * a[13];
    let v49 = v47 + v44;
    let v50 = v41 * a[15];
    let v51 = v49 - v48;
    let v52 = v46 * a[14];
    let v53 = v30 * a[9];
    let v54 = v51 - v50;
    let v55 = v42 * a[10];
    let v56 = v54 - v52;
    let v57 = v36 * a[11];
    let v58 = v53 + v57;
    let v59 = v32 * a[9];
    let v60 = v58 + v55;
    let v61 = v41 * a[11];
    let v62 = v60 - v59;
    let v63 = v62 - v61;
    let v64 = v46 * a[10];
    let v65 = v63 - v64;
    let v66 = a[4] * a[10];
    let v67 = xor_bits(v65, -0.0f32);
    let v68 = xor_bits(a[2], -0.0f32);
    let v69 = xor_bits(a[2], -0.0f32);
    let v70 = xor_bits(a[2], -0.0f32);
    let v71 = v66 * a[15];
    let v72 = a[8] * a[6];
    let v73 = v7 * a[12];
    let v74 = v1 * a[12];
    let v75 = v71 + v73;
    let v76 = a[8] * a[7];
    let v77 = a[4] * a[11];
    let v78 = a[8] * a[2];
    let v79 = v76 * a[14];
    let v80 = v75 + v79;
    let v81 = v72 * a[15];
    let v82 = v77 * a[14];
    let v83 = v80 - v74;
    let v84 = a[0] * a[11];
    let v85 = a[8] * a[3];
    let v86 = v83 - v81;
    let v87 = a[0] * a[10];
    let v88 = v87 * a[15];
    let v89 = v86 - v82;
    let v90 = v17 * a[12];
    let v91 = v22 * a[12];
    let v92 = xor_bits(v89, -0.0f32);
    let v93 = xor_bits(a[5], -0.0f32);
    let v94 = xor_bits(a[6], -0.0f32);
    let v95 = xor_bits(a[7], -0.0f32);
    let v96 = v88 + v90;
    let v97 = v85 * a[14];
    let v98 = v84 * a[14];
    let v99 = v96 + v97;
    let v100 = a[4] * a[3];
    let v101 = a[0] * a[7];
    let v102 = v78 * a[15];
    let v103 = v99 - v91;
    let v104 = a[4] * a[2];
    let v105 = v103 - v102;
    let v106 = a[0] * a[6];
    let v107 = v105 - v98;
    let v108 = v106 * a[15];
    let v109 = v30 * a[12];
    let v110 = v30 * a[8];
    let v111 = v108 + v109;
    let v112 = v85 * a[13];
    let v113 = v32 * a[12];
    let v114 = v100 * a[14];
    let v115 = v32 * a[8];
    let v116 = v111 + v114;
    let v117 = v104 * a[15];
    let v118 = v116 - v113;
    let v119 = v101 * a[14];
    let v120 = v118 - v117;
    let v121 = v100 * a[10];
    let v122 = v120 - v119;
    let v123 = v106 * a[11];
    let v124 = xor_bits(v122, -0.0f32);
    let v125 = xor_bits(a[1], -0.0f32);
    let v126 = xor_bits(a[2], -0.0f32);
    let v127 = xor_bits(a[3], -0.0f32);
    let v128 = v110 + v123;
    let v129 = v104 * a[11];
    let v130 = v128 + v121;
    let v131 = v101 * a[10];
    let v132 = a[8] * a[5];
    let v133 = v130 - v115;
    let v134 = a[4] * a[9];
    let v135 = v133 - v129;
    let v136 = v6 * a[12];
    let v137 = v135 - v131;
    let v138 = v76 * a[13];
    let v139 = v77 * a[13];
    let v140 = v134 * a[15];
    let v141 = v140 + v136;
    let v142 = v3 * a[12];
    let v143 = v141 + v138;
    let v144 = a[8] * a[1];
    let v145 = v143 - v142;
    let v146 = v132 * a[15];
    let v147 = v145 - v146;
    let v148 = v23 * a[12];
    let v149 = v147 - v139;
    let v150 = a[0] * a[9];
    let v151 = v150 * a[15];
    let v152 = v151 + v148;
    let v153 = v20 * a[12];
    let v154 = v152 + v112;
    let v155 = v84 * a[13];
    let v156 = v154 - v153;
    let v157 = v144 * a[15];
    let v158 = v156 - v157;
    let v159 = v158 - v155;
    let v160 = a[0] * a[5];
    let v161 = xor_bits(v159, -0.0f32);
    let v162 = xor_bits(a[1], -0.0f32);
    let v163 = xor_bits(a[2], -0.0f32);
    let v164 = xor_bits(a[3], -0.0f32);
    let v165 = a[4] * a[1];
    let v166 = v100 * a[9];
    let v167 = v100 * a[13];
    let v168 = v46 * a[12];
    let v169 = v46 * a[8];
    let v170 = v160 * a[15];
    let v171 = v170 + v168;
    let v172 = v42 * a[8];
    let v173 = v42 * a[12];
    let v174 = v171 + v167;
    let v175 = v165 * a[15];
    let v176 = v174 - v173;
    let v177 = v78 * a[13];
    let v178 = v101 * a[9];
    let v179 = v101 * a[13];
    let v180 = v176 - v175;
    let v181 = v180 - v179;
    let v182 = v160 * a[11];
    let v183 = v169 + v182;
    let v184 = v165 * a[11];
    let v185 = v183 + v166;
    let v186 = v2 * a[12];
    let v187 = v185 - v172;
    let v188 = v187 - v184;
    let v189 = v0 * a[12];
    let v190 = v188 - v178;
    let v191 = xor_bits(v190, -0.0f32);
    let v192 = xor_bits(0.0f32, 0.0f32);
    let v193 = xor_bits(0.0f32, 0.0f32);
    let v194 = xor_bits(0.0f32, 0.0f32);
    let v195 = v134 * a[14];
    let v196 = v150 * a[14];
    let v197 = v195 + v189;
    let v198 = v132 * a[14];
    let v199 = v72 * a[13];
    let v200 = v144 * a[14];
    let v201 = v197 + v199;
    let v202 = v66 * a[13];
    let v203 = v201 - v186;
    let v204 = v203 - v198;
    let v205 = v204 - v202;
    let v206 = v18 * a[12];
    let v207 = v196 + v206;
    let v208 = xor_bits(v205, -0.0f32);
    let v209 = xor_bits(a[5], 0.0f32);
    let v210 = xor_bits(a[6], 0.0f32);
    let v211 = xor_bits(a[7], 0.0f32);
    let v212 = v21 * a[12];
    let v213 = v207 + v177;
    let v214 = v213 - v212;
    let v215 = v214 - v200;
    let v216 = v87 * a[13];
    let v217 = v160 * a[14];
    let v218 = v215 - v216;
    let v219 = v104 * a[13];
    let v220 = v36 * a[12];
    let v221 = v217 + v220;
    let v222 = v41 * a[12];
    let v223 = v221 + v219;
    let v224 = v165 * a[14];
    let v225 = v223 - v222;
    let v226 = v106 * a[13];
    let v227 = v225 - v224;
    let v228 = v160 * a[10];
    let v229 = v165 * a[10];
    let v230 = v227 - v226;
    let v231 = v106 * a[9];
    let v232 = v104 * a[9];
    let v233 = xor_bits(v230, -0.0f32);
    let v234 = xor_bits(a[1], 0.0f32);
    let v235 = xor_bits(a[2], 0.0f32);
    let v236 = xor_bits(a[3], 0.0f32);
    let v237 = v36 * a[8];
    let v238 = v41 * a[8];
    let v239 = v237 + v228;
    let v240 = v239 + v232;
    let v241 = v240 - v238;
    let v242 = v241 - v229;
    let v243 = v242 - v231;
    let v244 = a[8] * a[7];
    let v245 = a[5] * a[10];
    let v246 = a[7] * a[10];
    let v247 = a[4] * a[10];
    let v248 = a[8] * a[5];
    let v249 = a[6] * a[11];
    let v250 = a[5] * a[11];
    let v251 = a[7] * a[9];
    let v252 = a[6] * a[9];
    let v253 = a[8] * a[6];
    let v254 = a[4] * a[9];
    let v255 = a[4] * a[11];
    let v256 = v249 * a[12];
    let v257 = v245 * a[15];
    let v258 = v249 * a[13];
    let v259 = v251 * a[14];
    let v260 = v258 + v257;
    let v261 = v246 * a[13];
    let v262 = v260 + v259;
    let v263 = v252 * a[15];
    let v264 = v262 - v261;
    let v265 = v250 * a[14];
    let v266 = v264 - v263;
    let v267 = v244 * a[14];
    let v268 = v266 - v265;
    let v269 = v247 * a[15];
    let v270 = v268 * a[0];
    let v271 = v256 + v269;
    let v272 = v246 * a[12];
    let v273 = v271 + v267;
    let v274 = v244 * a[13];
    let v275 = v253 * a[15];
    let v276 = v273 - v272;
    let v277 = v255 * a[14];
    let v278 = v250 * a[12];
    let v279 = v276 - v275;
    let v280 = v245 * a[12];
    let v281 = v251 * a[12];
    let v282 = v252 * a[12];
    let v283 = v279 - v277;
    let v284 = v253 * a[13];
    let v285 = v247 * a[13];
    let v286 = v283 * a[1];
    let v287 = v254 * a[15];
    let v288 = v270 - v286;
    let v289 = v254 * a[14];
    let v290 = v278 + v287;
    let v291 = v255 * a[13];
    let v292 = v280 + v289;
    let v293 = v290 + v274;
    let v294 = v292 + v284;
    let v295 = v248 * a[14];
    let v296 = v248 * a[15];
    let v297 = v293 - v281;
    let v298 = v294 - v282;
    let v299 = v297 - v296;
    let v300 = v298 - v295;
    let v301 = v299 - v291;
    let v302 = v300 - v285;
    let v303 = v301 * a[2];
    let v304 = v302 * a[3];
    let v305 = v288 + v303;
    let v306 = v305 - v304;
    let v307 = 1.0f32 / v306;
    let v308 = v307 * v16;
    let v309 = v307 * v37;
    let v310 = v307 * v56;
    let v311 = v307 * v67;
    let v312 = v307 * v92;
    let v313 = v307 * v107;
    let v314 = v307 * v124;
    let v315 = v307 * v137;
    let v316 = v307 * v149;
    let v317 = v307 * v161;
    let v318 = v307 * v181;
    let v319 = v307 * v191;
    let v320 = v307 * v208;
    let v321 = v307 * v218;
    let v322 = v307 * v233;
    let v323 = v307 * v243;
    [v308, v309, v310, v311, v312, v313, v314, v315, v316, v317, v318, v319, v320, v321, v322, v323]
}

pub(crate) fn norm4(v: [f32; 4]) -> [f32; 4] {
    let sq = [v[0] * v[0], v[1] * v[1], v[2] * v[2], v[3] * v[3]];
    let n = (sq[2] + sq[3]) + (sq[0] + sq[1]);
    if n > 1.1754943508222875e-35 {
        let k = 1.0f32 / n.sqrt();
        [k * v[0], k * v[1], k * v[2], k * v[3]]
    } else {
        v
    }
}

/// Renderer properties the legacy decal cache entry reads (SOURCE: the renderer decal-material binder). Booleans are
/// the property's byte value != 0.
pub const DECAL_CACHE_PROPS: [&str; 11] = [
    "Decal",
    "Decal.DiffuseMap",
    "Decal.NormalMap",
    "Decal.OrmMap",
    "Decal.EmissiveMap",
    "Decal.ApplyToAlbedo",
    "Decal.ApplyToNormal",
    "Decal.ApplyToOcclusion",
    "Decal.ApplyToRoughness",
    "Decal.ApplyToMetalness",
    "Emissive",
];

/// The legacy decal cache entry of one renderer (SOURCE, the binder writes it once per renderer):
/// - `Decal` clear or missing: not a decal renderer (the binder sets cache bit 1 and returns); `None`.
/// - Paths: the four map properties' string values; an empty or missing string binds the empty path (no texture).
/// - Request flags = 0x40 | ApplyToAlbedo | ApplyToNormal << 1 | ApplyToOcclusion << 2 | ApplyToRoughness << 3 |
///   ApplyToMetalness << 4 | Emissive << 5, passed with {diffuse, orm, normal, emissive} to the same slot request the
///   ECS path uses (`decal_slots::DecalTextures::request`, extra path = EmissiveMap).
/// - The five ApplyTo booleans control record flags 0x02 through 0x20 in `write_record`.
/// - Cache bits: 2 = decal renderer; 4 = `Emissive` set, which makes the update body read the emissive streams.
/// The decal07 states (flags 0x5f, cache 2) are the five ApplyTo on, Emissive off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecalCache {
    pub paths: crate::decal_slots::DecalPaths,
    pub request_flags: u8,
    pub channels: [bool; 5],
    pub cache_flags: u16,
}

impl DecalCache {
    /// `boolean(name)` = the property's byte value != 0 (false when missing); `string(name)` = its string value.
    pub fn from_props(boolean: impl Fn(&str) -> bool, string: impl Fn(&str) -> Option<String>) -> Option<Self> {
        if !boolean(DECAL_CACHE_PROPS[0]) {
            return None;
        }
        let path = |name: &str| string(name).filter(|s| !s.is_empty());
        let channels = [5, 6, 7, 8, 9].map(|i| boolean(DECAL_CACHE_PROPS[i]));
        let emissive = boolean(DECAL_CACHE_PROPS[10]);
        let request_flags = channels.iter().enumerate().fold(0x40u8, |f, (i, on)| if *on { f | (1 << i) } else { f }) | if emissive { 0x20 } else { 0 };
        Some(Self {
            paths: crate::decal_slots::DecalPaths {
                diffuse: path(DECAL_CACHE_PROPS[1]),
                normal: path(DECAL_CACHE_PROPS[2]),
                orm: path(DECAL_CACHE_PROPS[3]),
                extra: path(DECAL_CACHE_PROPS[4]),
            },
            request_flags,
            channels,
            cache_flags: 2 | if emissive { 4 } else { 0 },
        })
    }
    /// The update body reads the emissive streams only with cache bit 4.
    pub fn reads_emissive(&self) -> bool {
        self.cache_flags & 4 != 0
    }
    /// Requests the slots (one reference per renderer cache entry) and returns the record's slot block.
    pub fn slots(&self, textures: &mut crate::decal_slots::DecalTextures) -> DecalSlots {
        DecalSlots { indices: textures.request(&self.paths, self.request_flags), channels: self.channels }
    }
}

/// The original update body: one 112-byte decal record from the particle's inputs, its cache slots and the
/// attachment matrix. The allocator's record is all zero; every byte this body does not write stays zero.
pub fn write_record(inp: &DecalInputs, slots: &DecalSlots, attachment: &Mat4) -> [u8; DECAL_RECORD_BYTES] {
    let mut rec = [0u8; DECAL_RECORD_BYTES];
    // Multiply by pi before dividing by 180, then evaluate the cosine.
    let pi = std::f32::consts::PI;
    let cos_in = (inp.fade_in_angle * pi / 180.0).cos();
    let cos_out = (inp.fade_out_angle * pi / 180.0).cos();
    let mut flags: u16 = 0;
    if cos_in == cos_out {
        rec[0x31] = 0;
        rec[0x32] = 0;
    } else {
        rec[0x31] = cvtt_byte(clamp_src(cos_out, -1.0, 1.0) * 127.0);
        rec[0x32] = cvtt_byte(clamp_src(cos_in, -1.0, 1.0) * 127.0);
        flags = 1;
    }
    if inp.threshold_value > 0.0 && slots.indices[3] != NO_SLOT {
        flags |= 0x40;
    }
    let (intensity, focus) = inp.emissive.unwrap_or((0.0, 0.0));
    if intensity > 0.0 && slots.indices[7] != NO_SLOT {
        let z = ((intensity.ln() / 10.0f32.ln()) - 2.0) * 0.25;
        rec[0x3c] = q255(z);
        rec[0x3d] = q255(focus * 0.125);
        flags |= 0x80;
    }
    for (j, (slot, mask)) in [(0usize, 2u16), (2, 4), (4, 8), (5, 16), (6, 32)].into_iter().enumerate() {
        if slots.channels[j] && slots.indices[slot] != NO_SLOT {
            flags |= mask;
        }
    }
    rec[0x30] = q255(inp.edge_fade);
    // The threshold bytes are written in the gated branch and again unconditionally; the final writes are these.
    rec[0x34] = q255(inp.threshold_value);
    rec[0x35] = q255(inp.threshold_hardness);
    rec[0x3e..0x40].copy_from_slice(&flags.to_le_bytes());
    for (k, index) in slots.indices.iter().enumerate() {
        rec[0x60 + 2 * k..0x62 + 2 * k].copy_from_slice(&(*index as u16).to_le_bytes());
    }
    let [sx, sy, sz] = inp.size;
    let [px, py, pz] = inp.position;
    let s = compose([0.0; 4], [0.0, 0.0, 0.0, 1.0], [sx, sy, sz, 1.0]);
    let r = basis(inp.direction);
    let t = compose([px, py, pz, 0.0], [0.0, 0.0, 0.0, 1.0], [1.0; 4]);
    let f = mul_rows(&mul_rows(&s, &mul_rows(&r, &t)), attachment);
    let inv = inverse(&f);
    for row in 0..3 {
        for c in 0..4 {
            let at = row * 16 + c * 4;
            rec[at..at + 4].copy_from_slice(&inv[c * 4 + row].to_le_bytes());
        }
    }
    for (at, v) in [(0x40, norm4(f[0])), (0x50, norm4(f[1]))] {
        for (c, x) in v.iter().enumerate() {
            rec[at + 4 * c..at + 4 * c + 4].copy_from_slice(&x.to_le_bytes());
        }
    }
    angle_fade_diagnostic(&mut rec, cos_in, cos_out);
    rec
}

/// DIAGNOSTIC, not source: `D2R_DECAL_ANGLE` rewrites the angle fade of every record to test where blood decals
/// are lost in the terrain receiver. `off`: no angle fade (bytes +31 / +32 and flag 1 cleared); `swap`: bytes +31 and
/// +32 exchanged; `neg`: both cosines negated. Unset (default): the record as the update body writes it.
fn angle_fade_diagnostic(rec: &mut [u8; DECAL_RECORD_BYTES], cos_in: f32, cos_out: f32) {
    static MODE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let mode = MODE.get_or_init(|| std::env::var("D2R_DECAL_ANGLE").unwrap_or_default());
    if rec[0x3e] & 1 == 0 {
        return;
    }
    match mode.as_str() {
        "off" => {
            rec[0x31] = 0;
            rec[0x32] = 0;
            rec[0x3e] &= !1;
        }
        "swap" => rec.swap(0x31, 0x32),
        "neg" => {
            rec[0x31] = cvtt_byte(clamp_src(-cos_out, -1.0, 1.0) * 127.0);
            rec[0x32] = cvtt_byte(clamp_src(-cos_in, -1.0, 1.0) * 127.0);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantizers_follow_the_listing() {
        assert_eq!(cvtt_byte(-127.0), 0x81);
        assert_eq!(cvtt_byte(f32::NAN), 0);
        assert_eq!(q255(2.0), 255);
        assert_eq!(q255(-1.0), 0);
        assert_eq!(q255(0.7833333), 199);
        assert!(clamp_src(f32::NAN, 0.0, 1.0).is_nan());
    }

    #[test]
    fn straight_down_decal_at_origin() {
        let inp = DecalInputs {
            position: [0.0; 3],
            direction: [0.0, -1.0, 0.0],
            size: [2.0, 4.0, 8.0],
            edge_fade: 0.5,
            fade_in_angle: 0.0,
            fade_out_angle: 0.0,
            decal_weight: 1.0,
            threshold_value: 0.0,
            threshold_hardness: 0.0,
            emissive: None,
        };
        let slots = DecalSlots { indices: [0, 0, 0, NO_SLOT, 1, 2, 3, NO_SLOT], channels: [true; 5] };
        let rec = write_record(&inp, &slots, &IDENTITY);
        assert_eq!(u16::from_le_bytes([rec[0x3e], rec[0x3f]]), 0x3e);
        assert_eq!(rec[0x30], 127);
        assert_eq!(&rec[0x31..0x33], &[0, 0]);
        let f = |at: usize| f32::from_le_bytes(rec[at..at + 4].try_into().unwrap());
        // Straight down takes the fallback basis: right (1, 0, 0), row 1 = -direction (0, 1, 0).
        assert_eq!([f(0x40), f(0x44), f(0x48), f(0x4c)], [1.0, 0.0, 0.0, 0.0]);
        assert_eq!([f(0x50), f(0x54), f(0x58), f(0x5c)], [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(f(0x00), 0.5);
    }

    #[test]
    fn cache_entry_follows_the_binder() {
        use std::collections::HashMap;
        let blood: HashMap<&str, &str> = [
            ("Decal.DiffuseMap", "data/hd/vfx/textures/decal/t_fx_blood_splaters_decal_03_alb.texture"),
            ("Decal.NormalMap", "data/hd/vfx/textures/decal/t_fx_blood_splaters_decal_03_nrm.texture"),
            ("Decal.OrmMap", "data/hd/vfx/textures/decal/t_fx_blood_splaters_decal_03_orm.texture"),
            ("Decal.EmissiveMap", ""),
        ]
        .into();
        let on = |extra: &'static [&'static str]| move |n: &str| n == "Decal" || n.starts_with("Decal.ApplyTo") || extra.contains(&n);
        let string = |n: &str| blood.get(n).map(|s| s.to_string());
        let c = DecalCache::from_props(on(&[]), string).unwrap();
        assert_eq!((c.request_flags, c.cache_flags, c.channels), (0x5f, 2, [true; 5]), "decal07: flags 0x5f, cache 2");
        assert!(c.paths.extra.is_none() && !c.reads_emissive());
        let e = DecalCache::from_props(on(&["Emissive"]), string).unwrap();
        assert_eq!((e.request_flags, e.cache_flags), (0x7f, 6));
        assert!(DecalCache::from_props(|n| n != "Decal", string).is_none());
        let none = DecalCache::from_props(|n| n == "Decal", |_| None).unwrap();
        assert_eq!((none.request_flags, none.channels), (0x40, [false; 5]));
        let mut tex = crate::decal_slots::DecalTextures::new();
        let s = c.slots(&mut tex);
        assert_eq!(s.indices[7], crate::decal_slots::NO_SLOT16);
        assert!(s.indices[..7].iter().all(|i| *i != crate::decal_slots::NO_SLOT16));
    }

    fn fixture_path() -> Option<std::path::PathBuf> {
        if let Ok(p) = std::env::var("D2R_DECAL_FIXTURE") {
            return Some(p.into());
        }
        let rel = std::path::Path::new("S/diablo1121/decal/decal07-fixture.json");
        let mut dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        loop {
            for base in [dir.clone(), dir.join("d2rvs")] {
                if base.join(rel).is_file() {
                    return Some(base.join(rel));
                }
            }
            if !dir.pop() {
                return None;
            }
        }
    }

    /// The 454 captured blood-decal states of the decal07 fixture (local): inputs from capture01/death,
    /// identity attachment, cache flag 2 (no emissive streams), slots [0,0,0,4,1,2,3,65535], all channels on.
    #[test]
    #[ignore = "reads the private decal07 fixture (S/diablo1121/decal/decal07-fixture.json or D2R_DECAL_FIXTURE)"]
    fn records_match_the_454_captured_states() {
        let path = fixture_path().expect("decal07 fixture");
        let fx: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let idx: Vec<u32> = fx["resourceIndices"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as u32).collect();
        let slots = DecalSlots { indices: idx.try_into().unwrap(), channels: [true; 5] };
        let samples = fx["samples"].as_array().unwrap();
        assert_eq!(samples.len(), 454);
        let mut bad = Vec::new();
        for s in samples {
            let inputs = &s["inputs"];
            let inp = DecalInputs::read(
                |name| inputs.get(name).map(|w| w.as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u32).collect()),
                false,
            )
            .unwrap();
            let rec = write_record(&inp, &slots, &IDENTITY);
            let want = s["record"].as_str().unwrap();
            let got: String = rec.iter().map(|b| format!("{b:02x}")).collect();
            if got != want {
                let diff: Vec<usize> = (0..112).filter(|i| got[2 * i..2 * i + 2] != want[2 * i..2 * i + 2]).collect();
                bad.push(format!("frame {} slot {} bytes {:x?}", s["frame"], s["slot"], diff));
            }
        }
        println!("decal1160: {} / 454 records byte-exact", 454 - bad.len());
        assert!(bad.is_empty(), "{} mismatches, first: {:?}", bad.len(), &bad[..bad.len().min(8)]);
    }
}
