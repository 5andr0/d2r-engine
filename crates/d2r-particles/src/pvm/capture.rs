//! Frame records of the running instance.
//! - `FrameView`: per-particle renderer inputs (allocation-light, for packaging/streaming).
//! - `frame_json`: byte-identical replica of the probe's `captureFrame` line (gallery, audit) for
//!   verification against probe captures.
use super::bind::{EffectProgram, render_field, stored_constant};
use super::runtime::EffectInstance;
use std::fmt::Write;

/// probe `D2R_ICE_SOURCE_IDENTITIES`: the SelfID / ParentID renderer inputs (semantic 9 / 10, native
/// type 26 = int2) of a particle that carries a host source identity pair resolve to that pair's
/// self / parent word, as `[lo, hi, 0, 0]`. `None` for any other input or a particle without identity.
pub fn source_identity_words(inp: &InputPlan, identity: Option<(u64, u64)>) -> Option<[u32; 4]> {
    let (s, pa) = identity.filter(|_| inp.native_type == 26 && (inp.semantic == 9 || inp.semantic == 10))?;
    let id = if inp.semantic == 9 { s } else { pa };
    Some([id as u32, (id >> 32) as u32, 0, 0])
}
/// C++ `std::ostream << float` (default: precision 6, `%g`, MSVC two-digit exponent).
pub fn fmt_g6(x: f32) -> String {
    let x = x as f64;
    if x.is_nan() {
        return if x.is_sign_negative() { "-nan(ind)".into() } else { "nan".into() };
    }
    if x.is_infinite() {
        return if x < 0.0 { "-inf".into() } else { "inf".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let sci = format!("{:.5e}", x);
    let (mant, exp) = sci.split_once('e').unwrap();
    let e: i32 = exp.parse().unwrap();
    let strip = |s: String| -> String {
        if s.contains('.') {
            let t = s.trim_end_matches('0');
            t.trim_end_matches('.').to_owned()
        } else {
            s
        }
    };
    if (-4..6).contains(&e) {
        strip(format!("{:.*}", (5 - e) as usize, x))
    } else {
        let m = strip(mant.to_owned());
        format!("{}e{}{:02}", m, if e < 0 { '-' } else { '+' }, e.abs())
    }
}
fn json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 32 => {
                let _ = write!(out, "\\u00{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Precomputed per-input resolution (field name, native type, external slot or constant).
#[derive(Clone, Debug)]
pub struct InputPlan {
    pub renderer: usize,
    pub semantic: u32,
    pub storage: u32,
    pub name: String,
    pub field: String,
    pub native_type: u32,
    pub slot: Option<u16>,
    pub constant: Option<[u32; 4]>,
}
/// Per-layer capture plan (immutable, shared with the program).
#[derive(Clone, Debug)]
pub struct LayerPlan {
    pub inputs: Vec<InputPlan>,
    pub inv_life: Option<u16>,
    pub fields: Vec<(usize, String, u32, u16)>,
}
pub fn plan(program: &EffectProgram) -> crate::Result<Vec<LayerPlan>> {
    let model = program.model();
    let mut out = Vec::new();
    for (li, lp) in program.layers.iter().enumerate() {
        let cache = program.cache(li);
        let mut inputs = Vec::new();
        for (ri, r) in lp.renderers.iter().enumerate() {
            for inp in &r.inputs {
                let (field, native_type) = render_field(model, cache, lp, inp.storage as usize);
                let binding = lp.binding(&field);
                let slot = binding.map(|b| b.resolved_slot());
                let constant = if binding.is_none() { stored_constant(model, cache, inp.storage as usize)? } else { None };
                inputs.push(InputPlan { renderer: ri, semantic: inp.semantic, storage: inp.storage, name: inp.name.clone(), field, native_type, slot, constant });
            }
        }
        let inv_life = lp.binding("self.invLife").map(|b| b.resolved_slot());
        let mut fields = Vec::new();
        for fi in 0..lp.render_field_count {
            let (field, ty) = render_field(model, cache, lp, fi);
            if let Some(b) = lp.binding(&field) {
                fields.push((fi, field, ty, b.resolved_slot()));
            }
        }
        out.push(LayerPlan { inputs, inv_life, fields });
    }
    Ok(out)
}

impl EffectInstance {
    /// Exact `captureFrame(out, model, runtime, frame, false, limit, audit=true)` line (no newline).
    pub fn frame_json(&self, plans: &[LayerPlan], frame: u64, limit: usize) -> String {
        let mut o = String::with_capacity(4096);
        let _ = write!(o, "{{\"kind\":\"frame\",\"frame\":{frame},\"dt\":0.016666666666666666,\"layers\":[");
        for (li, lp) in self.program.layers.iter().enumerate() {
            if li > 0 {
                o.push(',');
            }
            let _ = write!(o, "{{\"index\":{li},\"sourceUid\":");
            json_str(&mut o, &lp.source_uid);
            let _ = write!(o, ",\"alive\":{},\"spawned\":{},\"particlesOmitted\":false,\"particles\":[", self.alive(li), self.spawned_totals[li]);
            let pool = &self.pools[li];
            let ec = pool.ext_count;
            let plan = &plans[li];
            let mut first = true;
            let mut captured = 0;
            for (pi, p) in pool.particles.iter().enumerate() {
                if p.is_dead() {
                    continue;
                }
                if limit > 0 && captured >= limit {
                    break;
                }
                captured += 1;
                if !first {
                    o.push(',');
                }
                first = false;
                let ext = &pool.ext[pi * ec..(pi + 1) * ec];
                let _ = write!(o, "{{\"slot\":{pi},\"selfId\":{},\"inputs\":[", p.self_id);
                for (k, inp) in plan.inputs.iter().enumerate() {
                    if k > 0 {
                        o.push(',');
                    }
                    let _ = write!(o, "{{\"renderer\":{},\"semantic\":{},\"storage\":{},\"name\":", inp.renderer, inp.semantic, inp.storage);
                    json_str(&mut o, &inp.name);
                    o.push_str(",\"field\":");
                    json_str(&mut o, &inp.field);
                    let _ = write!(o, ",\"nativeType\":{}", inp.native_type);
                    let resolved = inp.slot.filter(|s| (*s as usize) < ec);
                    // probe D2R_ICE_SOURCE_IDENTITIES: SelfID / ParentID inputs (semantic 9 / 10, int2) carry the
                    // source identity pair.
                    let source = source_identity_words(inp, p.source_identity);
                    let _ = write!(o, ",\"resolved\":{}", if resolved.is_some() || inp.constant.is_some() || source.is_some() { "true" } else { "false" });
                    if let Some(w) = source {
                        let _ = write!(o, ",\"origin\":\"original-formula-own-host-source-identity\",\"components\":2,\"words\":[{},{},0,0]", w[0], w[1]);
                    }
                    if let Some(s) = resolved {
                        let v = ext[s as usize];
                        let _ = write!(o, ",\"slot\":{s},\"bank\":{},\"components\":{},\"words\":[{},{},{},{}]", v.b, v.n, v.l[0], v.l[1], v.l[2], v.l[3]);
                    }
                    if let Some(c) = inp.constant {
                        let _ = write!(o, ",\"origin\":\"sourceConstant\",\"words\":[{},{},{},{}]", c[0], c[1], c[2], c[3]);
                    }
                    o.push('}');
                }
                o.push(']');
                if let Some((s, pa)) = p.source_identity {
                    let _ = write!(o, ",\"sourceSelfIdentityWords\":[{},{}],\"sourceParentIdentityWords\":[{},{}]", s as u32, (s >> 32) as u32, pa as u32, (pa >> 32) as u32);
                }
                let _ = write!(o, ",\"parentSelfId\":{},\"lifeRatio\":{},\"fields\":[", p.parent_self_id, fmt_g6(p.life_ratio));
                let mut ff = true;
                if let Some(s) = plan.inv_life.filter(|s| (*s as usize) < ec) {
                    let b = lp.binding("self.invLife").unwrap();
                    let _ = write!(o, "{{\"field\":\"self.invLife\",\"slot\":{s},\"canonical\":{},\"value\":{}}}", b.canonical, fmt_g6(ext[s as usize].f(0)));
                    ff = false;
                }
                for (fi, field, ty, s) in &plan.fields {
                    if *s as usize >= ec {
                        continue;
                    }
                    if !ff {
                        o.push(',');
                    }
                    ff = false;
                    let v = ext[*s as usize];
                    let _ = write!(o, "{{\"storage\":{fi},\"field\":");
                    json_str(&mut o, field);
                    let _ = write!(o, ",\"type\":{ty},\"words\":[{},{},{},{}]}}", v.l[0], v.l[1], v.l[2], v.l[3]);
                }
                o.push_str("]}");
            }
            o.push_str("]}");
        }
        o.push_str("]}");
        o
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn g6_matches_ostream() {
        use super::fmt_g6;
        assert_eq!(fmt_g6(0.0), "0");
        assert_eq!(fmt_g6(1.0), "1");
        assert_eq!(fmt_g6(0.5), "0.5");
        assert_eq!(fmt_g6(1.0 / 60.0), "0.0166667");
        assert_eq!(fmt_g6(123456.0), "123456");
        assert_eq!(fmt_g6(1234567.0), "1.23457e+06");
        assert_eq!(fmt_g6(0.0001), "0.0001");
        assert_eq!(fmt_g6(0.00001), "1e-05");
        assert_eq!(fmt_g6(-2.5), "-2.5");
    }
}
