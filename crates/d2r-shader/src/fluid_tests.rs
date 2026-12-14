use crate::{
    cache::CacheIdentity,
    fluid::{self, FluidDomain, FluidStage},
};
#[test]
fn fluid_profiles_and_fixed_domain_are_closed() {
    for s in FluidStage::ALL {
        let p = fluid::profile(s);
        fluid::validate_profile(&p).unwrap();
        let mut bad = p.clone();
        bad.offset += 1;
        assert!(fluid::validate_profile(&bad).is_err());
        assert!(
            crate::compiler::extract_compute_original(&bad, |_| panic!(
                "unknown profile must fail before loading"
            ))
            .is_err()
        );
        let d = FluidDomain::retained_component(s);
        d.validate(s).unwrap();
        for view in fluid::structured_views(s) {
            view.validate_bound_range(0, view.exact_view_bytes).unwrap();
            assert!(view.validate_bound_range(4, view.exact_view_bytes).is_err());
            assert!(
                view.validate_bound_range(0, view.exact_view_bytes + 4)
                    .is_err()
            );
        }
        let value = serde_json::to_value(&d).unwrap();
        for (key, old) in value.as_object().unwrap() {
            let mut q = value.clone();
            q[key] = match old {
                serde_json::Value::String(x) => serde_json::json!(format!("{x}!")),
                serde_json::Value::Number(n) => serde_json::json!(n.as_u64().unwrap() + 1),
                serde_json::Value::Array(x) => {
                    let mut x = x.clone();
                    x[0] = serde_json::json!(x[0].as_u64().unwrap() + 1);
                    serde_json::json!(x)
                }
                _ => panic!("domain shape"),
            };
            if let Ok(q) = serde_json::from_value::<FluidDomain>(q) {
                assert!(q.validate(s).is_err(), "{key}")
            }
        }
        let mut q = value;
        q["unknown"] = serde_json::json!(true);
        assert!(serde_json::from_value::<FluidDomain>(q).is_err());
        for n in 0..64 {
            assert!(crate::fluid_storage::lower(&vec![0; n], s, &d).is_err());
            assert!(crate::fluid_registers::lower(&vec![0; n], s).is_err());
        }
    }
}
#[test]
#[ignore = "requires exact original fluid CPU products"]
fn original_fluid_whole_programs_and_cache_domains() {
    let base = std::path::PathBuf::from(
        std::env::var_os("D2R_FLUID_TEST_PROBE").expect("D2R_FLUID_TEST_PROBE"),
    );
    let receipt: serde_json::Value =
        serde_json::from_slice(&std::fs::read(base.join("receipt.json")).unwrap()).unwrap();
    let compiler = serde_json::from_value(receipt["compiler"].clone()).unwrap();
    for s in FluidStage::ALL {
        let p = fluid::profile(s);
        let d = FluidDomain::retained_component(s);
        let bytes = std::fs::read(base.join(&p.identity).join("translated.spv")).unwrap();
        let (a, b) = fluid::convert(&bytes, &p, &d).unwrap();
        assert_eq!(crate::sha256(&b), fluid::expected_lowered(s));
        assert_eq!(
            b,
            std::fs::read(base.join(&p.identity).join("lowered.spv")).unwrap()
        );
        let id = CacheIdentity::original_fluid_wgsl(&p, &compiler, &bytes, &d).unwrap();
        crate::cache::validate(&id, &a, &b).unwrap();
        assert_eq!(
            a.layout.entry_points[0].workgroup_size,
            Some(if s == FluidStage::Update0 {
                [64, 1, 1]
            } else {
                [8, 8, 1]
            })
        );
        let bindings = a
            .material_entrypoint_resource_usage
            .iter()
            .filter(|r| r.entrypoint_used)
            .map(|r| r.binding)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            bindings,
            match s {
                FluidStage::Update0 => [7, 10, 96].into(),
                FluidStage::Cull0 => [96, 97].into(),
                FluidStage::Accumulate0 => [96, 97, 100].into(),
            }
        );
        let storage = a.fluid_storage_lowering.as_ref().unwrap();
        let regs = a.fluid_register_lowering.as_ref().unwrap();
        assert_eq!(regs.storage_class, 6);
        assert_eq!(
            storage.barriers_retained,
            if s == FluidStage::Accumulate0 { 2 } else { 0 }
        );
        assert_eq!(
            storage.atomics_retained,
            if s == FluidStage::Accumulate0 { 1 } else { 0 }
        );
        for n in 0..256 {
            let mut q = bytes.clone();
            let at = (n * 7919) % q.len();
            q[at] ^= 1 << (n % 8);
            assert!(fluid::convert(&q, &p, &d).is_err());
        }
        let mut bad = id.clone();
        bad.fluid_domain = None;
        assert!(bad.key().is_err());
        let mut bad = id.clone();
        bad.fluid_lowering_revision = Some("unknown".into());
        assert!(bad.key().is_err());
        let mut bad = id.clone();
        bad.fluid_domain.as_mut().unwrap().dispatch[0] += 1;
        assert!(bad.key().is_err());
        let mut bad = a.clone();
        bad.fluid_register_lowering = None;
        assert!(crate::cache::validate(&id, &bad, &b).is_err());
        let mut bad = a.clone();
        bad.fluid_storage_lowering.as_mut().unwrap().source_reads += 1;
        assert!(crate::cache::validate(&id, &bad, &b).is_err());
        let mut bad = a.clone();
        bad.fluid_register_lowering.as_mut().unwrap().casts[0].original_id += 1;
        assert!(crate::cache::validate(&id, &bad, &b).is_err());
        let mut bad = a.clone();
        bad.layout.entry_points[0].workgroup_size = Some([1, 1, 1]);
        assert!(crate::cache::validate(&id, &bad, &b).is_err());
        let mut bad = a.clone();
        bad.material_entrypoint_resource_usage.clear();
        assert!(crate::cache::validate(&id, &bad, &b).is_err());
        let mut bad = a.clone();
        bad.layout.resources[0].minimum_binding_size = Some(999);
        assert!(crate::cache::validate(&id, &bad, &b).is_err());
    }
}
