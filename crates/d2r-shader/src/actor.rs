//! Exact accepted actor/hair source profiles, not generic material selection.
use crate::compiler::{OriginalProfile, Stage};
#[derive(Clone, Copy, Debug)]
pub enum ActorShader {
    ActorVertex4,
    ActorDepthVertex4,
    HairOpaque6,
    HairWeighted7,
    HairDepthVelocity0,
    ActorSkin152,
    ActorBody104,
}
impl ActorShader {
    pub const ALL: [Self; 7] = [
        Self::ActorVertex4,
        Self::ActorDepthVertex4,
        Self::HairOpaque6,
        Self::HairWeighted7,
        Self::HairDepthVelocity0,
        Self::ActorSkin152,
        Self::ActorBody104,
    ];
}
pub fn profile(shader: ActorShader) -> OriginalProfile {
    let (stage, path, resource, resource_bytes, offset, byte_count, dxbc, descriptor_count) =
        match shader {
            ActorShader::ActorVertex4 => (
                Stage::Vertex,
                "vs_models_v.bin",
                "9cedad26a9cbdafad11f960a624842cd526914b0d612c5cca27fc3c463f5c555",
                31684,
                13560,
                3452,
                "62ab1cfbbd7ae1458782eb416bd82e55ffcf726ca783c6903b5d436620e9b49b",
                3,
            ),
            ActorShader::ActorDepthVertex4 => (
                Stage::Vertex,
                "vs_models_shadows_v.bin",
                "d1e61af87be432205ddfe94b6713b8f65e30cf524dc88d8a284e03f5c5b28f99",
                32052,
                17992,
                2732,
                "6301c1740ffeb9d8b0a8069262d5d1d84402d08d455e09e3919dfe5086622e1d",
                3,
            ),
            ActorShader::HairOpaque6 => (
                Stage::Fragment,
                "ps_hair_p.bin",
                "76891757acac4fe7ba0367c014444b5cdf034d09824da94d1ac7c2b4e7a016e7",
                982356,
                307668,
                59404,
                "79a13e5e3a60959701dbbf430a75029754b9fc9ce8b3801af172cc6c008fbee3",
                29,
            ),
            ActorShader::HairWeighted7 => (
                Stage::Fragment,
                "ps_hair_p.bin",
                "76891757acac4fe7ba0367c014444b5cdf034d09824da94d1ac7c2b4e7a016e7",
                982356,
                367164,
                57528,
                "7c2cd8ea2c470bfc2f14aa8713bcec9fa7940fea29c6aaa78c3f70f33f4dbeae",
                30,
            ),
            ActorShader::HairDepthVelocity0 => (
                Stage::Fragment,
                "ps_hair_velocity_p.bin",
                "830c13e33ddd59807a870910980af526639f3f7b4f32bb15e57aec5894842fb8",
                948,
                236,
                712,
                "a49c2f5a958198cedc1af3fb490ee045762aca4c6bd5a06e2e4c4ca93868ea9d",
                3,
            ),
            ActorShader::ActorSkin152 => (
                Stage::Fragment,
                "ps_models_p.bin",
                "af7daf1fd88d3e76460e2a22e497eedcd3e4a4e94299654b21bcf717196d958a",
                12012288,
                9372644,
                67504,
                "e961dcf8b85b6536eb9375d3a71c77ee0b709c42f9ae541f7ff2cf6d8e4521d6",
                40,
            ),
            ActorShader::ActorBody104 => (
                Stage::Fragment,
                "ps_models_p.bin",
                "af7daf1fd88d3e76460e2a22e497eedcd3e4a4e94299654b21bcf717196d958a",
                12012288,
                6391168,
                62968,
                "d63ba46f230de4f4e31f8e81a0325eec2f9b8a4e1c4239561db5ba9b95a57c4b",
                38,
            ),
        };
    OriginalProfile {
        identity: format!("actor177-{shader:?}-v1"),
        stage,
        path: format!("data/hd/shaders/{path}"),
        resource_sha256: resource.into(),
        resource_bytes,
        offset,
        byte_count,
        dxbc_sha256: dxbc.into(),
        descriptor_count,
    }
}
pub fn is_actor(profile: &OriginalProfile) -> bool {
    ActorShader::ALL.into_iter().any(|s| {
        let p = self::profile(s);
        p.identity == profile.identity
            && p.dxbc_sha256 == profile.dxbc_sha256
            && p.resource_sha256 == profile.resource_sha256
            && p.offset == profile.offset
            && p.byte_count == profile.byte_count
            && p.resource_bytes == profile.resource_bytes
            && p.stage == profile.stage
            && p.descriptor_count == profile.descriptor_count
            && p.path == profile.path
    })
}
