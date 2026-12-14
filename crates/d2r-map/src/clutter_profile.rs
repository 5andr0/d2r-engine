//! Exact fixed LOD0 source profile; metadata only, no scatter or shader choice.
pub(super) struct ModelProfile {
    pub declared: &'static str,
    pub physical: &'static str,
    pub sha: &'static str,
    pub meshes: &'static [MeshProfile],
}
pub(super) struct MeshProfile {
    pub name: &'static str,
    pub material: &'static str,
    pub stride: u32,
    pub vertices: u32,
    pub raw_sha: &'static str,
    pub fields: [Option<(u32, u32)>; 3],
    pub maps: &'static [(&'static str, &'static str, bool)],
}
pub(super) const MODELS: &[ModelProfile] = &[
    ModelProfile {
        declared: "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_flowers/daisy02.model",
        physical: "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_flowers/daisy02_lod0.model",
        sha: "094fe4757e842d41b8a978855aaa46bd16d1e9c3a2880f3f15cd73ae12bf51a9",
        meshes: &[MeshProfile {
            name: "daisy02Shape",
            material: "Daisy",
            stride: 24,
            vertices: 3128,
            raw_sha: "732bba4977ed5e72026cc1d486b16c9c2d4a1102bae2f2c63a140cf9fae51a6d",
            fields: [
                Some((19, 0x00000001)),
                Some((10, 0x3f7d70a4)),
                Some((19, 0x00000000)),
            ],
            maps: &[
                (
                    "AlbedoTexture",
                    "data/hd/env/foliage/global/texture/act1_daisies_alb.texture",
                    false,
                ),
                (
                    "NormalTexture",
                    "data/hd/env/foliage/global/texture/act1_daisies_nrm.texture",
                    false,
                ),
                (
                    "ORMTexture",
                    "data/hd/env/foliage/global/texture/act1_daisies_orm.texture",
                    false,
                ),
                (
                    "BackscatterTexture",
                    "data/hd/env/foliage/global/texture/act1_daisies_B.texture",
                    false,
                ),
            ],
        }],
    },
    ModelProfile {
        declared: "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_flowers/daisy03.model",
        physical: "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_flowers/daisy03_lod0.model",
        sha: "c7e6f6ffa763def325e907ba76484964e7384bf17010163ff497a814017ace4f",
        meshes: &[MeshProfile {
            name: "daisy03Shape",
            material: "Daisy",
            stride: 24,
            vertices: 313,
            raw_sha: "ddd0a24460dc28850b548a190ba7d20a3a1627c860aa8e9fb9efcd26eb610e5b",
            fields: [
                Some((19, 0x00000001)),
                Some((10, 0x3f7d70a4)),
                Some((19, 0x00000000)),
            ],
            maps: &[
                (
                    "AlbedoTexture",
                    "data/hd/env/foliage/global/texture/act1_daisies_alb.texture",
                    false,
                ),
                (
                    "NormalTexture",
                    "data/hd/env/foliage/global/texture/act1_daisies_nrm.texture",
                    false,
                ),
                (
                    "ORMTexture",
                    "data/hd/env/foliage/global/texture/act1_daisies_orm.texture",
                    false,
                ),
                (
                    "BackscatterTexture",
                    "data/hd/env/foliage/global/texture/act1_daisies_B.texture",
                    false,
                ),
            ],
        }],
    },
    ModelProfile {
        declared: "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_grass/grass_clump01.model",
        physical: "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_grass/grass_clump01_lod0.model",
        sha: "9389a2cc3d78d0c5bece244154712c23cc24dee68c12e8ca780842fdedca3413",
        meshes: &[
            MeshProfile {
                name: "grass_clump03Shape",
                material: "grassclumps01_a",
                stride: 24,
                vertices: 288,
                raw_sha: "412e4f543fff1c1bf8323e435f5e2038f27dd1b819005e2f5232b14fc63cbb09",
                fields: [
                    Some((19, 0x00000001)),
                    Some((10, 0x3e99999a)),
                    Some((19, 0x00000000)),
                ],
                maps: &[
                    (
                        "AlbedoTexture",
                        "data/hd/env/foliage/global/texture/act1_grassclumps_alb.texture",
                        false,
                    ),
                    (
                        "NormalTexture",
                        "data/hd/env/foliage/global/texture/act1_grassclumps_nrm.texture",
                        false,
                    ),
                    (
                        "ORMTexture",
                        "data/hd/env/foliage/global/texture/act1_grassclumps_orm.texture",
                        false,
                    ),
                    (
                        "BackscatterTexture",
                        "data/hd/global/textures/black4x4_alb.texture",
                        true,
                    ),
                ],
            },
            MeshProfile {
                name: "grass_clump01Shape",
                material: "grassclumps01_a",
                stride: 24,
                vertices: 288,
                raw_sha: "0af1915a66f79029a4ec61765683510ddb9859699b4c578c6644782d7f899fd1",
                fields: [
                    Some((19, 0x00000001)),
                    Some((10, 0x3e99999a)),
                    Some((19, 0x00000000)),
                ],
                maps: &[
                    (
                        "AlbedoTexture",
                        "data/hd/env/foliage/global/texture/act1_grassclumps_alb.texture",
                        false,
                    ),
                    (
                        "NormalTexture",
                        "data/hd/env/foliage/global/texture/act1_grassclumps_nrm.texture",
                        false,
                    ),
                    (
                        "ORMTexture",
                        "data/hd/env/foliage/global/texture/act1_grassclumps_orm.texture",
                        false,
                    ),
                    (
                        "BackscatterTexture",
                        "data/hd/global/textures/black4x4_alb.texture",
                        true,
                    ),
                ],
            },
        ],
    },
    ModelProfile {
        declared: "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_grunge/mud01.model",
        physical: "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_grunge/mud01_lod0.model",
        sha: "214dfc1fc968fd97d592bc5a56c83054bf24a74cbf5371290634091432610e53",
        meshes: &[MeshProfile {
            name: "polySurfaceShape18",
            material: "Act3_spider_lumpy_dirt01",
            stride: 20,
            vertices: 4,
            raw_sha: "fd4a23bb1a28b6ccc79cb0ce0ed3be9cf58cc0bfad5241c15afb11e3ea2eacf7",
            fields: [
                Some((19, 0x00000001)),
                Some((10, 0x3f000000)),
                Some((19, 0x00000000)),
            ],
            maps: &[
                (
                    "AlbedoTexture",
                    "data/hd/env/texture/global/decal/act1/act1_lumpy_dirt01_alb.texture",
                    false,
                ),
                (
                    "NormalTexture",
                    "data/hd/env/texture/global/decal/act1/act1_lumpy_dirt01_nrm.texture",
                    false,
                ),
                (
                    "ORMTexture",
                    "data/hd/env/texture/global/decal/act1/act1_lumpy_dirt01_orm.texture",
                    false,
                ),
                (
                    "BackscatterTexture",
                    "data/hd/env/foliage/global/texture/default_B.texture",
                    false,
                ),
            ],
        }],
    },
    ModelProfile {
        declared: "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_grunge/mud_puddle01.model",
        physical: "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_grunge/mud_puddle01_lod0.model",
        sha: "fe0335a17a7aa09f803a2c8dca4d3f89e7b3a070ad5f145cc1a44836463bb019",
        meshes: &[MeshProfile {
            name: "polySurfaceShape20",
            material: "act3_mud01",
            stride: 20,
            vertices: 4,
            raw_sha: "fd4a23bb1a28b6ccc79cb0ce0ed3be9cf58cc0bfad5241c15afb11e3ea2eacf7",
            fields: [
                Some((19, 0x00000001)),
                Some((10, 0x3edc28f6)),
                Some((19, 0x00000000)),
            ],
            maps: &[
                (
                    "AlbedoTexture",
                    "data/hd/env/texture/global/decal/act1/act1_mud01_ALB.texture",
                    false,
                ),
                (
                    "NormalTexture",
                    "data/hd/env/texture/global/decal/act3/act3_mud01_NRM.texture",
                    false,
                ),
                (
                    "ORMTexture",
                    "data/hd/env/texture/global/decal/act3/act3_mud01_ORM.texture",
                    false,
                ),
                (
                    "BackscatterTexture",
                    "data/hd/env/foliage/global/texture/default_B.texture",
                    false,
                ),
            ],
        }],
    },
    ModelProfile {
        declared: "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_weeds/weeds03.model",
        physical: "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_weeds/weeds03_lod0.model",
        sha: "5c80feedd706fc1f1095216f185e8d44c5defaee0104aa62cb52d87cdc5ea34d",
        meshes: &[MeshProfile {
            name: "weeds03Shape",
            material: "Weeds",
            stride: 24,
            vertices: 532,
            raw_sha: "f6037860c5f1390406b297402faf908f3d38d09f796bab9cae363118666b4620",
            fields: [
                Some((19, 0x00000001)),
                Some((10, 0x3f051eb8)),
                Some((19, 0x00000001)),
            ],
            maps: &[
                (
                    "AlbedoTexture",
                    "data/hd/env/foliage/global/texture/act1_weeds_alb.texture",
                    false,
                ),
                (
                    "NormalTexture",
                    "data/hd/env/foliage/global/texture/act1_weeds_nrm.texture",
                    false,
                ),
                (
                    "ORMTexture",
                    "data/hd/env/foliage/global/texture/act1_weeds_orm.texture",
                    false,
                ),
                (
                    "BackscatterTexture",
                    "data/hd/env/foliage/global/texture/act1_weeds_B.texture",
                    false,
                ),
            ],
        }],
    },
    ModelProfile {
        declared: "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_weeds/weeds_patch01.model",
        physical: "data/hd/env/model/global/decorator/act1/outdoors/act1_outdoors_weeds/weeds_patch01_lod0.model",
        sha: "21e51fbc14f6995f6151811987023c7d030f6433a464b4da41ed17a596b93679",
        meshes: &[MeshProfile {
            name: "weeds_patch01Shape",
            material: "Weeds",
            stride: 24,
            vertices: 175,
            raw_sha: "a660b0e3705ac675a539574945049a84f27e5d6c9c7dce985473ca9c962a6c1e",
            fields: [
                Some((19, 0x00000001)),
                Some((10, 0x3f051eb8)),
                Some((19, 0x00000001)),
            ],
            maps: &[
                (
                    "AlbedoTexture",
                    "data/hd/env/foliage/global/texture/act1_weeds_alb.texture",
                    false,
                ),
                (
                    "NormalTexture",
                    "data/hd/env/foliage/global/texture/act1_weeds_nrm.texture",
                    false,
                ),
                (
                    "ORMTexture",
                    "data/hd/env/foliage/global/texture/act1_weeds_orm.texture",
                    false,
                ),
                (
                    "BackscatterTexture",
                    "data/hd/env/foliage/global/texture/act1_weeds_B.texture",
                    false,
                ),
            ],
        }],
    },
    ModelProfile {
        declared: "data/hd/env/model/global/decorator/act3/act3_jungle_sticks/stick02.model",
        physical: "data/hd/env/model/global/decorator/act3/act3_jungle_sticks/stick02_lod0.model",
        sha: "e73c83052b39b63444a7578d94427039b6d80524bd948fa081a7d37629c61100",
        meshes: &[MeshProfile {
            name: "stick02Shape",
            material: "jungle_sticks",
            stride: 20,
            vertices: 112,
            raw_sha: "8c0c4021a4aae2674147242fe055c1fb9b0ccb911d4d903a905b7d7aa0a0c588",
            fields: [Some((19, 0x00000000)), Some((10, 0x3f000000)), None],
            maps: &[
                (
                    "AlbedoTexture",
                    "data/hd/env/texture/global/decorator/act3/act3_stick01_alb.texture",
                    false,
                ),
                (
                    "NormalTexture",
                    "data/hd/env/texture/global/decorator/act3/act3_stick01_nrm.texture",
                    false,
                ),
                (
                    "ORMTexture",
                    "data/hd/env/texture/global/decorator/act3/act3_stick01_orm.texture",
                    false,
                ),
            ],
        }],
    },
];
pub(super) const TEXTURES: &[(&str, &str, u32)] = &[
    (
        "data/hd/env/foliage/global/texture/act1_daisies_alb.texture",
        "1ab6d40e66f815dcef697aa0838d7aea4bf05e6f74e44cb7abbb906427faf20a",
        62,
    ),
    (
        "data/hd/env/foliage/global/texture/act1_daisies_nrm.texture",
        "2762c4ab2e3b431355159adfee0024b46ae0aa72d44172e07b2866dd7c59f0ec",
        61,
    ),
    (
        "data/hd/env/foliage/global/texture/act1_daisies_orm.texture",
        "2d05cb73cbd47aae3327cc077a7ae80502986ba61684f609b80f1baece802218",
        61,
    ),
    (
        "data/hd/env/foliage/global/texture/act1_daisies_b.texture",
        "9da840313c95ccb3dcd4b291d77cf1697769c7e241e2f9e55c26497620216cf7",
        63,
    ),
    (
        "data/hd/env/foliage/global/texture/act1_grassclumps_alb.texture",
        "8d17ad13b1932763eea9d510c7bea03469abe2e7b3d5cc3d1782784c80969321",
        62,
    ),
    (
        "data/hd/env/foliage/global/texture/act1_grassclumps_nrm.texture",
        "ca686a43e111f4524dbf157357b74e58b66a77a60dc8e987594b89a8543c16a2",
        61,
    ),
    (
        "data/hd/env/foliage/global/texture/act1_grassclumps_orm.texture",
        "05c7d80be57227639d36b81d668e2592b49b26de731e13e7df5b410aa487f972",
        61,
    ),
    (
        "data/hd/global/textures/black4x4_alb.texture",
        "c14a630ae2602d1db2f3ca0ea4226e89a4db2a4e6f703d39bd7e13c0e38de4c9",
        61,
    ),
    (
        "data/hd/env/texture/global/decal/act1/act1_lumpy_dirt01_alb.texture",
        "28af4c77e05429f4f8034043c265e9b6b93b620004fa1890030deed5a7692550",
        62,
    ),
    (
        "data/hd/env/texture/global/decal/act1/act1_lumpy_dirt01_nrm.texture",
        "89fe5b492762440f6fb3516ef48268575f08e1cf481bd0034f97c4990523869f",
        61,
    ),
    (
        "data/hd/env/texture/global/decal/act1/act1_lumpy_dirt01_orm.texture",
        "68713973368e497873081894bf7bdb90a7425d70e5ebc3d956d4184cc018095c",
        61,
    ),
    (
        "data/hd/env/foliage/global/texture/default_b.texture",
        "70799e0ef6d6d2024ffd4fde6cb2ed8a1c5fbe977b069c51fe3f16f3644ca1c9",
        63,
    ),
    (
        "data/hd/env/texture/global/decal/act1/act1_mud01_alb.texture",
        "53fe40544f3722f0ef852b0a2b888ea783e507c1e3719b62de453752f35d8c77",
        62,
    ),
    (
        "data/hd/env/texture/global/decal/act3/act3_mud01_nrm.texture",
        "b4f585fe7a5f4fafda4873f6f95566dcd3c1763531f139bad79d1916a536e697",
        61,
    ),
    (
        "data/hd/env/texture/global/decal/act3/act3_mud01_orm.texture",
        "cc65442363a05c1b4a8b6ae5d48e048c751932d5c8ee4fc56da327d187bb17e2",
        61,
    ),
    (
        "data/hd/env/foliage/global/texture/act1_weeds_alb.texture",
        "cb90d76ac57beb73734eb2f5ade2e8dc1ff133f93f7fed9949de30b4d2cd2151",
        62,
    ),
    (
        "data/hd/env/foliage/global/texture/act1_weeds_nrm.texture",
        "3931968e7ae5a68590918e38f207ab0cda926ca4935ca2d05fa349568e9a3d56",
        61,
    ),
    (
        "data/hd/env/foliage/global/texture/act1_weeds_orm.texture",
        "673fb30986b598ea8e5bc5265c7280331fd1211c943a43f41f1c712124b63b8d",
        61,
    ),
    (
        "data/hd/env/foliage/global/texture/act1_weeds_b.texture",
        "4b616611a794c016c4085a471026203a0b1b632e2fe2b4f0cab9b0f24c7dfacf",
        63,
    ),
    (
        "data/hd/env/texture/global/decorator/act3/act3_stick01_alb.texture",
        "06e3aa88b0c0f4ac04d70833c7e020e3b04269b6ea74646d41c1fb8fff3293ca",
        62,
    ),
    (
        "data/hd/env/texture/global/decorator/act3/act3_stick01_nrm.texture",
        "7dbe3fbfea684e42379bb93f3eb4447baf67a1dcef9101701c326efec6dea0bd",
        61,
    ),
    (
        "data/hd/env/texture/global/decorator/act3/act3_stick01_orm.texture",
        "4d8c10b0167bba1a502844102ab25fa9af3025e6b671945c3a8f0d0fe21f02a8",
        61,
    ),
];
pub const BIOME_LOGICAL: &str = "data/hd/env/biome/act1_outdoors.json";
pub const BIOME_SHA: &str = "9e0984603423b135e2ae9f890dd8780c3f1cb663232a98bec4cc5966e9d1f670";
