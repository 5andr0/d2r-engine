//! Decoded-content fingerprint of a `RendererPrepared`: every renderer-visible
//! field and SHA-256 of every byte view, independent of the key, ticket and
//! backing allocation layout. Equal fingerprints mean the renderer receives the
//! same inputs (used to compare generated against pinned preparation).
//!
//! bank_template: an R32Float texture (the A5 grass t41, 4 B/texel; the compute shader reads
//! only `.x`) is fingerprinted in its from_window_sources RGBA32F form `(x, 0, 0, 0)`
//! ([`crate::renderer_prep::legacy_r32_texture`], the same equivalence as `legacy_grass_input`),
//! so the A5 generated path and the pinned region-5 rows (RGBA32F) compare equal exactly when every
//! height value is equal.
use super::hex;
use crate::renderer_prep::{ByteView, Mesh, Packet, RendererPrepared, Result, Texture, TextureBinding, legacy_r32_texture};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn view(v: &ByteView) -> Result<Value> {
    Ok(json!([v.len(), hex(v.sha256()?)]))
}
/// (content id, fingerprint) of a texture, R32Float in its RGBA32F form.
///
/// The renderer names the grass inputs and the grass atlas by the backing identity of
/// their views (no content hash on load), so a texture's `id`, `path` and `payloadSHA256` can differ
/// between two backings of equal bytes. The fingerprint leaves them out and names each texture by the
/// SHA-256 of the rest: descriptor, shape, lengths, reserved asset and every subresource's content hash.
fn texture(t: &Texture) -> Result<(String, Value)> {
    let (declaration, v) = match legacy_r32_texture(t)? {
        Some((descriptor, declaration, subs)) => (declaration, json!({"descriptor":descriptor,
            "reserved_asset":t.reserved_asset(),
            "subresources":subs.iter().map(|(n, s)| json!([n, hex(*s)])).collect::<Vec<_>>()})),
        None => (t.declaration().clone(), json!({"descriptor":t.descriptor(),
            "reserved_asset":t.reserved_asset(),
            "subresources":t.subresources().iter().map(view).collect::<Result<Vec<_>>>()?})),
    };
    let mut v = v;
    let mut declaration = declaration;
    if let Some(d) = declaration.as_object_mut() {
        for name in ["id", "path", "payloadSHA256"] {
            d.remove(name);
        }
    }
    v["declaration"] = declaration;
    let id = hex(Sha256::digest(serde_json::to_vec(&v).unwrap_or_default()));
    v["identity"] = Value::String(id.clone());
    Ok((id, v))
}
fn binding(b: &TextureBinding, texture: &str) -> Value {
    json!({"header":b.header(),"stage":format!("{:?}",b.stage()),"slot":b.slot(),
        "prior_reference":b.prior_reference(),"texture":texture})
}
fn mesh(m: &Mesh, textures: &mut std::collections::BTreeMap<String, (String, Value)>) -> Result<Value> {
    let mut bindings = Vec::new();
    for b in m.bindings() {
        let id = b.texture().identity().to_string();
        if !textures.contains_key(&id) {
            let t = texture(b.texture())?;
            textures.insert(id.clone(), t);
        }
        bindings.push(binding(b, &textures[&id].0));
    }
    // mesh: the geometry key is named from the packet's stored mesh keys or the views' backings (no content
    // hash on load), so it can differ between equal inputs; the views' content hashes above cover the bytes.
    Ok(json!({"vertices":view(m.vertices())?,"indices":view(m.indices())?,"constants":view(m.constants())?,
        "nv":m.vertex_count(),"ni":m.index_count(),"stride":m.stride(),"topology":m.topology(),
        "attributes":m.attributes(),"bindings":bindings}))
}
fn packet(p: &Packet) -> Result<Value> {
    let mut textures = std::collections::BTreeMap::new();
    let terrain = mesh(p.terrain(), &mut textures)?;
    let models = p.models().iter().map(|m| mesh(m, &mut textures)).collect::<Result<Vec<_>>>()?;
    let textures: std::collections::BTreeMap<String, Value> = textures.into_values().collect();
    Ok(json!({"profile":p.profile(),"extent":p.extent(),"logical_sha256":hex(p.logical_sha256()),
        "logical_bytes":p.logical_bytes(),"point_count":p.point_count(),"points":view(p.points())?,
        "terrain":terrain,"models":models,"textures":textures}))
}
/// `{"bank","foliage","grass"}` decoded fingerprint (no key/ticket fields).
pub fn prepared_fingerprint(p: &RendererPrepared) -> Result<Value> {
    let g = p.grass()?;
    let mut grass_textures = std::collections::BTreeMap::new();
    let inputs = g.inputs().iter().map(|b| {
        let (id, t) = texture(b.texture())?;
        let v = binding(b, &id);
        grass_textures.insert(id, t);
        Ok(v)
    }).collect::<Result<Vec<_>>>()?;
    Ok(json!({
        "bank":packet(p.packet(0)?)?,
        "foliage":packet(p.packet(1)?)?,
        "grass":{"extent":g.extent(),"capacity":g.capacity(),
            "constants":g.constants().iter().map(view).collect::<Result<Vec<_>>>()?,
            "inputs":inputs,"input_textures":grass_textures,
            "compute_shader":view(g.compute_shader())?,"vertex_shader":view(g.vertex_shader())?,
            "triangles":view(g.triangles())?,"triangle_count":g.triangle_count(),
            "atlas":texture(g.atlas())?.1,"wind":view(g.wind())?},
    }))
}
