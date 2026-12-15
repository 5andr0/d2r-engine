//! The original `Diablo_Liquid_Ribbon.pkma` draw (Nihlathak death "Blood stringy", the Travincal
//! blood slide, the Sand Maggot goo spit). The material factory matches material names by the prefix
//! `Diablo_Liquid`, so ribbons use the liquid material class. Like liquid billboards, they draw with
//! `vs_popcorn_liquid_v` as the vertex shader and `ps_popcorn_liquid_billboard_p` as the
//! pixel shader.
//!
//! SOURCE (the original VS, all permutations): CB4 word 30 = 1 selects the ribbon addressing, particle index
//! `min((SV_VertexID + 2) >> 2, word31 - 1)`: vertices 0 and 1 of quad k read stream entry k, vertices 2 and 3 entry
//! k + 1. A draw therefore carries one chain of nodes (newest first, the `enchant::node_vertices` order:
//! newer side 0, newer side 1, older side 0, older side 1) and one quad per consecutive node pair. UV_MODE 0 takes the
//! vertex UV (ATTR3); UV_MODE 1 (CorrectDeformation) the quad corner `vid & 3` remapped by ATTR5 (the CustomU
//! coefficients, `affine`) and ATTR6 (the deformation ratios, `ratios`).
//!
//! The chain is built as the Uber ribbon node path builds it (`ribbon_segments`: points grouped by
//! parentSelfId, ordered by selfId; side vectors `node_side` of the authored mode 0/1/2; CustomU kernel
//! `kernel_uv` with the TextureUVs flags of `ribbon_flags`).
//!
//! HYPOTHESIS (not traced): the ribbon billboarder's normal and tangent. The receiver writes the quad's face normal
//! turned to the eye and the tangent along +u of the quad's own UVs (bitangent sign +1, as the liquid billboard
//! writer). UNRESOLVED: the original per-node draw split (the host draws each chain of at most 64 nodes as one
//! packet; a longer chain continues in the next packet from its last node).
use super::super::M4;
use super::{LiquidBillboardParticle, LiquidMaterial, LiquidPacket, MAX_QUADS, put_entry, vertex_camera};
use crate::map_particles::enchant::{affine, kernel_uv, ratios, segment_node_sides};
use crate::{Result, need};
use bytemuck::{Pod, Zeroable};

/// The liquid ribbon vertex: the billboard vertex (position, normal, tangent, uv) and the UV_MODE 1 inputs ATTR5
/// (UVRemap = CustomU coefficients) and ATTR6 (UVFactors = deformation ratios).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub struct RibbonVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 4],
    pub uv: [f32; 2],
    pub uv_remap: [f32; 4],
    pub uv_factors: [f32; 4],
}
const _: () = assert!(size_of::<RibbonVertex>() == 80);

/// The request of one liquid ribbon renderer (source properties).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RibbonRequest {
    /// Authored `General.BillboardingMode` of the ribbon (0 view aligned, 1 side axis, 2 axis).
    pub mode: u32,
    /// CorrectDeformation: the UV_MODE 1 pair.
    pub uv_mode: bool,
    /// The kernel flags (FlipU, FlipV, Rotate) of `ribbon_flags`.
    pub flags: [bool; 3],
    pub uv: bool,
    pub alpha_remap: bool,
    pub color_map: bool,
}

/// The ribbon-only stream fields of one node.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NodeFields {
    pub uv: bool,
    pub alpha_remap: bool,
    pub color_map: bool,
    pub alpha_cursor: [f32; 2],
    pub dissolve_uv: [f32; 4],
    pub color_map_uv: [f32; 4],
}

/// One live ribbon point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RibbonNode {
    pub self_id: u64,
    pub parent: u64,
    /// The billboard fields: `position`, `size` = the half width (semantic 1), `axis0` = the axis (semantic 8; zero
    /// when unbound) and the liquid streams.
    pub fields: LiquidBillboardParticle,
    pub extra: NodeFields,
    /// `CustomTextureU.TextureU` (None: unbound; the kernel then takes 0 at the older and 1 at the newer node).
    pub texture_u: Option<f32>,
}

/// The chains of `nodes`: grouped by parentSelfId, each ordered newest (highest selfId) first; chains of one node
/// draw nothing and are dropped.
pub fn chains(nodes: &[RibbonNode]) -> Vec<Vec<RibbonNode>> {
    let mut groups: std::collections::BTreeMap<u64, Vec<RibbonNode>> = std::collections::BTreeMap::new();
    for n in nodes {
        groups.entry(n.parent).or_default().push(*n);
    }
    groups
        .into_values()
        .filter(|g| g.len() >= 2)
        .map(|mut g| {
            g.sort_by_key(|n| std::cmp::Reverse(n.self_id));
            g
        })
        .collect()
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| a[k] - b[k])
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(v: [f64; 3]) -> [f64; 3] {
    let n = dot(v, v).sqrt();
    if n > 1e-12 { v.map(|x| x / n) } else { [0.; 3] }
}
fn f64x3(v: [f32; 3]) -> [f64; 3] {
    v.map(f64::from)
}

/// The four vertices of the quad between `newer` (stream entry k) and `older` (entry k + 1) of `chain` (newest
/// first): newer side 0, newer side 1, older side 0, older side 1. `k` indexes `chain`.
pub fn quad(chain: &[RibbonNode], k: usize, request: &RibbonRequest, eye: [f32; 3]) -> [RibbonVertex; 4] {
    let eye = f64x3(eye);
    let pos = |i: usize| f64x3(chain[i].fields.position);
    let axis = |i: usize| (request.mode != 0).then(|| f64x3(chain[i].fields.axis0));
    let last = chain.len() - 1;
    let (b, a) = (k, k + 1);
    // The TextureU of both endpoints, or the former 0 (older) .. 1 (newer) (`node_vertices`).
    let (ua, ub) = match (chain[a].texture_u, chain[b].texture_u) {
        (Some(ua), Some(ub)) => (f64::from(ua), f64::from(ub)),
        _ => (0.0, 1.0),
    };
    let (sb, sa) = segment_node_sides(
        request.mode,
        pos((a + 1).min(last)),
        pos(a),
        pos(b),
        pos(b.saturating_sub(1)),
        axis(a),
        axis(b),
        eye,
    );
    let mut p = [[0f64; 3]; 4];
    let mut uv = [(0f64, 0f64); 4];
    for (v, (node, s, x)) in [(b, sb, 0.5), (b, sb, 0.5), (a, sa, -0.5), (a, sa, -0.5)].into_iter().enumerate() {
        let sign = if v % 2 == 0 { 1.0 } else { -1.0 };
        let w = f64::from(chain[node].fields.size);
        let c = pos(node);
        p[v] = std::array::from_fn(|j| c[j] + sign * s[j] * w);
        uv[v] = kernel_uv(request.flags, ua, ub, x, 0.5 * sign);
    }
    // Face normal from full quad diagonals `(p2 - p1) x (p3 - p0)` so tapered tips (where either
    // endpoint has width 0) keep a valid non-zero face normal, then orient toward the eye.
    let mut normal = unit(cross(sub(p[2], p[1]), sub(p[3], p[0])));
    if dot(normal, normal) < 0.25 {
        let spine = sub(pos(b), pos(a));
        normal = unit(cross(spine, sb));
        if dot(normal, normal) < 0.25 {
            normal = unit(cross(spine, sa));
        }
    }
    let centre: [f64; 3] = std::array::from_fn(|j| (p[0][j] + p[1][j] + p[2][j] + p[3][j]) * 0.25);
    if dot(normal, sub(eye, centre)) < 0.0 {
        normal = normal.map(|x| -x);
    }
    // Tangent = d position / d u from triangle (0, 1, 2) or (2, 1, 3) when a tip tapers to zero width,
    // Gram-Schmidt orthogonalized against `normal` so grazing/twisted quads keep an orthonormal frame.
    let tri_tangent = |i0: usize, i1: usize, i2: usize| -> [f64; 3] {
        let (e1, e2) = (sub(p[i1], p[i0]), sub(p[i2], p[i0]));
        if dot(e1, e1) <= 1e-18 || dot(e2, e2) <= 1e-18 {
            return [0.0; 3];
        }
        let (du1, dv1) = (uv[i1].0 - uv[i0].0, uv[i1].1 - uv[i0].1);
        let (du2, dv2) = (uv[i2].0 - uv[i0].0, uv[i2].1 - uv[i0].1);
        let det = du1 * dv2 - du2 * dv1;
        if det.abs() > 1e-12 {
            unit(std::array::from_fn(|j| (e1[j] * dv2 - e2[j] * dv1) / det))
        } else {
            [0.0; 3]
        }
    };
    let mut raw_t = tri_tangent(0, 1, 2);
    if dot(raw_t, raw_t) < 0.25 {
        raw_t = tri_tangent(2, 1, 3);
    }
    if dot(raw_t, raw_t) < 0.25 {
        raw_t = unit(sub(pos(b), pos(a)));
    }
    let proj = dot(raw_t, normal);
    let ortho_t = unit(std::array::from_fn(|j| raw_t[j] - proj * normal[j]));
    let tangent = if dot(ortho_t, ortho_t) >= 0.25 { ortho_t } else { raw_t };
    let remap = affine(request.flags, ub as f32, ua as f32);
    let pf: [[f32; 3]; 4] = p.map(|q| q.map(|x| x as f32));
    let ratios = ratios(&pf);
    std::array::from_fn(|v| RibbonVertex {
        position: pf[v],
        normal: normal.map(|x| x as f32),
        tangent: [tangent[0] as f32, tangent[1] as f32, tangent[2] as f32, 1.0],
        uv: [uv[v].0 as f32, uv[v].1 as f32],
        uv_remap: remap,
        uv_factors: ratios[v],
    })
}

impl LiquidPacket {
    /// The packets of one chain (newest first, at least two nodes): at most `MAX_QUADS` nodes per
    /// packet, a longer chain continues from the last node of the previous packet. Words 30..32 = (1, nodes, nodes).
    pub fn ribbon(
        chain: &[RibbonNode],
        request: &RibbonRequest,
        world: &M4,
        view: &M4,
        projection: &M4,
        material: &LiquidMaterial,
    ) -> Result<Vec<Self>> {
        need(chain.len() >= 2, "liquid ribbon chain of fewer than two nodes")?;
        let (vertex_camera, eye) = vertex_camera(world, view, projection)?;
        // The quads over the whole chain (each node's side vector from its own neighbours), then split.
        let quads: Vec<[RibbonVertex; 4]> = (0..chain.len() - 1).map(|k| quad(chain, k, request, eye)).collect();
        let mut out = Vec::new();
        let mut start = 0;
        while start + 1 < chain.len() {
            let end = (start + MAX_QUADS).min(chain.len());
            let nodes = &chain[start..end];
            let mut packet = Self {
                vertices: Vec::new(),
                stream: Box::new([0; super::STREAM_BYTES_MAX]),
                ribbon: Vec::with_capacity((nodes.len() - 1) * 4),
                material: material.0,
                vertex_camera,
            };
            packet.material[30] = 1;
            packet.material[31] = nodes.len() as u32;
            packet.material[32] = nodes.len() as u32;
            for (i, n) in nodes.iter().enumerate() {
                put_entry(&mut packet.material, &mut packet.stream[..], i, &n.fields, Some(&n.extra));
            }
            for q in &quads[start..end - 1] {
                packet.ribbon.extend_from_slice(q);
            }
            need(packet.ribbon.iter().all(|v| v.position.iter().chain(&v.uv).all(|x| x.is_finite())), "liquid ribbon vertex not finite")?;
            out.push(packet);
            start = end - 1;
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_particles::enchant::node_vertices;
    use crate::map_particles::live_particles::RibbonSeg;
    use crate::map_particles::{floats, ident, translate};

    fn fields(i: usize) -> LiquidBillboardParticle {
        let v = |n: usize| (32 * i + n) as f32;
        let t = i as f32;
        LiquidBillboardParticle {
            // A bent chain (newest first is the highest i).
            position: [0.7 * t, 0.15 * t * t, 0.05 * t],
            size: 0.2 + 0.01 * t,
            axis0: [0.1, 0.2 + 0.05 * t, 1.0],
            roughness: v(1),
            normal_intensity: v(2),
            speckle_intensity: v(3),
            cubemap_intensity: v(4),
            alpha_threshold: v(5),
            liquid_hardness: v(6),
            edge_control: v(7),
            edge_hardness: v(8),
            base_uv_scale_and_offset: [v(9), v(10), v(11), v(12)],
            edge_color: [v(13), v(14), v(15)],
            center_color: [v(16), v(17), v(18)],
            mask_distort: [v(19), v(20), v(21), v(22), v(23)],
            plane5: None,
        }
    }

    /// `n` nodes of parent 7 with selfIds 10.., shuffled; TextureU = the node age ratio when `u`.
    fn nodes(n: usize, u: bool) -> Vec<RibbonNode> {
        let mut out: Vec<_> = (0..n)
            .map(|i| RibbonNode {
                self_id: 10 + i as u64,
                parent: 7,
                fields: fields(i),
                extra: NodeFields {
                    uv: true,
                    alpha_remap: true,
                    color_map: true,
                    alpha_cursor: [(32 * i + 24) as f32, (32 * i + 25) as f32],
                    dissolve_uv: std::array::from_fn(|k| (32 * i + 26 + k) as f32),
                    color_map_uv: std::array::from_fn(|k| (32 * i + 28 + k) as f32 + 0.5),
                },
                texture_u: u.then_some(i as f32 / n as f32),
            })
            .collect();
        // Not in selfId order (the pool order is not).
        out.reverse();
        out.swap(0, n / 2);
        out
    }

    fn request(mode: u32, flags: [bool; 3]) -> RibbonRequest {
        RibbonRequest { mode, uv_mode: true, flags, uv: true, alpha_remap: true, color_map: true }
    }

    #[test]
    fn chains_group_by_parent_newest_first_and_drop_single_nodes() {
        let mut all = nodes(5, false);
        all.push(RibbonNode { self_id: 99, parent: 3, ..all[0] });
        all.push(RibbonNode { self_id: 4, parent: 1, ..all[0] });
        all.push(RibbonNode { self_id: 2, parent: 1, ..all[0] });
        let chains = chains(&all);
        assert_eq!(chains.len(), 2);
        assert_eq!(chains[0].iter().map(|n| n.self_id).collect::<Vec<_>>(), [4, 2]);
        assert_eq!(chains[1].iter().map(|n| n.self_id).collect::<Vec<_>>(), [14, 13, 12, 11, 10]);
    }

    /// Every quad equals the Uber node path's `node_vertices` (positions and kernel UVs) for the same nodes, in
    /// every mode, kernel flag set and with or without TextureU; the UV_MODE 1 words are `affine` (newer, older)
    /// and `ratios` of the quad.
    #[test]
    fn quads_match_the_uber_node_kernel() {
        let eye = [3.0, -9.0, 14.0];
        for u in [false, true] {
            let chain = chains(&nodes(6, u)).remove(0);
            let n = chain.len();
            // Ascending selfId order for node_vertices.
            let asc: Vec<&RibbonNode> = chain.iter().rev().collect();
            let point = |i: usize| {
                let f = &asc[i].fields;
                Some((f.position.map(f64::from), f64::from(f.size), Some(f.axis0.map(f64::from)), asc[i].texture_u.map(f64::from)))
            };
            for mode in 0..=2 {
                for bits in 0..8u8 {
                    let flags = [bits & 1 != 0, bits & 2 != 0, bits & 4 != 0];
                    let r = request(mode, flags);
                    for k in 0..n - 1 {
                        let q = quad(&chain, k, &r, eye);
                        let (b, a) = (n - 1 - k, n - 2 - k);
                        let seg = RibbonSeg { a, transform: [0.; 12], uv: None, chain: [a.saturating_sub(1), a, b, (b + 1).min(n - 1)] };
                        let want = node_vertices(&point, &seg, mode, eye.map(f64::from), flags).unwrap();
                        for v in 0..4 {
                            for j in 0..3 {
                                assert!((f64::from(q[v].position[j]) - want[v][j]).abs() < 1e-5, "mode {mode} flags {flags:?} k {k} v {v}");
                            }
                            assert!((f64::from(q[v].uv[0]) - want[v][3]).abs() < 1e-6 && (f64::from(q[v].uv[1]) - want[v][4]).abs() < 1e-6);
                            assert!(q[v].normal.iter().chain(&q[v].tangent).all(|x| x.is_finite()));
                            assert_eq!(q[v].tangent[3], 1.0);
                        }
                        let (ua, ub) = if u { (chain[k + 1].texture_u.unwrap(), chain[k].texture_u.unwrap()) } else { (0.0, 1.0) };
                        assert_eq!(q[0].uv_remap, affine(flags, ub, ua));
                        let ratios = ratios(&q.map(|v| v.position));
                        assert!((0..4).all(|v| q[v].uv_factors == ratios[v] && q[v].uv_remap == q[0].uv_remap));
                    }
                }
            }
        }
    }

    /// Packet words and stream: ribbon addressing (30 = 1), one entry per node in chain order, the base fields at the
    /// billboard offsets and the UV_DISTORTION, ALPHA_REMAP and LIQUID_COLOR_MAP fields at their own words.
    #[test]
    fn ribbon_packet_words_and_stream() {
        let chain = chains(&nodes(5, true)).remove(0);
        let r = request(1, [false; 3]);
        let material = LiquidMaterial([0; super::super::MATERIAL_BYTES / 4], 1, true);
        let (world, view) = (translate([5., 8., 1.]), translate([-11.6, -0.9, -17.5]));
        let packets = LiquidPacket::ribbon(&chain, &r, &world, &view, &ident(), &material).unwrap();
        assert_eq!(packets.len(), 1);
        let p = &packets[0];
        assert_eq!(&p.material[30..33], &[1, 5, 5]);
        assert!(p.vertices.is_empty());
        assert_eq!(p.ribbon.len(), 16);
        assert_eq!(&p.material[42..54], &[0, 256, 512, 768, 1024, 1280, 1536, 1792, 128, 464, 3072, 3840]);
        assert_eq!([p.material[41], p.material[57], p.material[58], p.material[59]], [288, 5632, 5888, 400]);
        let (_, eye) = vertex_camera(&world, &view, &ident()).unwrap();
        for (i, node) in chain.iter().enumerate() {
            let f = &node.fields;
            let x = &node.extra;
            assert_eq!(floats::<1>(&p.stream[..], p.material[42] as usize + i * 4).unwrap(), [f.roughness]);
            assert_eq!(floats::<1>(&p.stream[..], p.material[49] as usize + i * 4).unwrap(), [f.edge_hardness]);
            assert_eq!(floats::<4>(&p.stream[..], (p.material[50] as usize + i) * 16).unwrap(), f.base_uv_scale_and_offset);
            assert_eq!(floats::<3>(&p.stream[..], p.material[53] as usize + i * 12).unwrap(), f.center_color);
            assert_eq!(floats::<4>(&p.stream[..], (p.material[41] as usize + i) * 16).unwrap(), [f.mask_distort[0], f.mask_distort[1], f.mask_distort[2], f.mask_distort[3]]);
            assert_eq!(floats::<1>(&p.stream[..], p.material[57] as usize + i * 4).unwrap(), [f.mask_distort[4]]);
            assert_eq!(floats::<2>(&p.stream[..], p.material[58] as usize + i * 8).unwrap(), x.alpha_cursor);
            assert_eq!(floats::<4>(&p.stream[..], (p.material[59] as usize + i) * 16).unwrap(), x.dissolve_uv);
            assert_eq!(floats::<4>(&p.stream[..], (p.material[51] as usize + i) * 16).unwrap(), x.color_map_uv);
        }
        for k in 0..4 {
            assert_eq!(&p.ribbon[k * 4..k * 4 + 4], &quad(&chain, k, &r, eye));
        }
        // Without the optional features the words stay zero.
        let bare: Vec<_> = chain.iter().map(|n| RibbonNode { extra: NodeFields::default(), ..*n }).collect();
        let p = LiquidPacket::ribbon(&bare, &r, &world, &view, &ident(), &material).unwrap().remove(0);
        assert_eq!([p.material[41], p.material[51], p.material[57], p.material[58], p.material[59]], [0; 5]);
        // A single node draws nothing.
        assert!(LiquidPacket::ribbon(&chain[..1], &r, &world, &view, &ident(), &material).is_err());
    }

    /// A chain longer than the host allocation continues in the next packet from the previous packet's last node; the
    /// quads equal those of the whole chain.
    #[test]
    fn long_chain_splits_with_one_shared_node() {
        let chain = chains(&nodes(130, false)).remove(0);
        let r = request(0, [false, true, false]);
        let material = LiquidMaterial([0; super::super::MATERIAL_BYTES / 4], 0, false);
        let (world, view) = (ident(), translate([-1., -2., -40.]));
        let packets = LiquidPacket::ribbon(&chain, &r, &world, &view, &ident(), &material).unwrap();
        assert_eq!(packets.iter().map(|p| p.material[31]).collect::<Vec<_>>(), [64, 64, 4]);
        let (_, eye) = vertex_camera(&world, &view, &ident()).unwrap();
        let all: Vec<RibbonVertex> = (0..129).flat_map(|k| quad(&chain, k, &r, eye)).collect();
        let joined: Vec<RibbonVertex> = packets.iter().flat_map(|p| p.ribbon.iter().copied()).collect();
        assert_eq!(joined, all);
        for (p, first) in packets.iter().zip([0usize, 63, 126]) {
            assert_eq!(floats::<1>(&p.stream[..], p.material[42] as usize).unwrap(), [chain[first].fields.roughness]);
        }
    }

    #[test]
    fn tapered_tip_and_edge_on_quad_keep_orthonormal_frame() {
        let mut chain = chains(&nodes(3, false)).remove(0);
        // Taper the newest tip to width 0 (`p[0] == p[1]`), where triangle (0, 1, 2) has zero area.
        chain[0].fields.size = 0.0;
        let r = request(0, [false; 3]);
        let q = quad(&chain, 0, &r, [3.0, -9.0, 14.0]);
        for v in &q {
            let n_len = (v.normal[0] * v.normal[0] + v.normal[1] * v.normal[1] + v.normal[2] * v.normal[2]).sqrt();
            let t_len = (v.tangent[0] * v.tangent[0] + v.tangent[1] * v.tangent[1] + v.tangent[2] * v.tangent[2]).sqrt();
            let nt = v.normal[0] * v.tangent[0] + v.normal[1] * v.tangent[1] + v.normal[2] * v.tangent[2];
            assert!((n_len - 1.0).abs() < 1e-4, "tapered tip normal length {n_len}");
            assert!((t_len - 1.0).abs() < 1e-4, "tapered tip tangent length {t_len}");
            assert!(nt.abs() < 1e-4, "normal/tangent not orthogonal: dot={nt}");
            assert_eq!(v.tangent[3], 1.0);
        }

        // Edge-on mode-0 chain aligned with the camera ray keeps valid width and orthonormal frame.
        let mut straight = chains(&nodes(3, false)).remove(0);
        for (i, node) in straight.iter_mut().enumerate() {
            node.fields.position = [0.0, 0.0, (2 - i) as f32];
            node.fields.size = 0.5;
        }
        let q_edge = quad(&straight, 0, &r, [0.0, 0.0, -10.0]);
        let edge_width = sub(q_edge[0].position.map(f64::from), q_edge[1].position.map(f64::from));
        assert!((dot(edge_width, edge_width).sqrt() - 1.0).abs() < 1e-4, "edge-on quad collapsed");
        let n0 = q_edge[0].normal;
        assert!(((n0[0] * n0[0] + n0[1] * n0[1] + n0[2] * n0[2]).sqrt() - 1.0).abs() < 1e-4);
    }
}
