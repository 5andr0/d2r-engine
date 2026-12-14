use std::{fs, path::Path};
use iridia::{Stage, StageFacts, SystemValue, ScalarType, Value};
use serde_json::json;
fn main() -> Result<(),Box<dyn std::error::Error>> {
    let args:Vec<_>=std::env::args().collect();
    let input=Path::new(&args[1]); let out=Path::new(&args[2]); fs::create_dir(out)?;
    let mut rows=vec![];
    for (name,locations,used) in [
        ("unused_inputs",vec![0,3],vec![true,false,false,true]),
        ("unused_od",vec![0,3],vec![true,false,false,true]),
        ("all_used",vec![0,1,2,3],vec![true,true,true,true]),
        ("conditional_used",vec![0,1,3],vec![true,true,false,true])
    ] {
        let bytes=fs::read(input.join(format!("{name}.dxbc")))?;
        let p=iridia_dxbc::lift(&bytes)?;
        p.validate().map_err(|e|format!("{e:?}"))?;
        assert_eq!(p.interface.inputs.len(),4);
        assert_eq!(p.interface.inputs.iter().map(|v|v.used).collect::<Vec<_>>(),used);
        let io=iridia::entry_io(&p.interface)?;
        let emitted=io.arguments.iter().map(|a|match a.binding { iridia_naga::Binding::Location{location,..}=>location,_=>panic!() }).collect::<Vec<_>>();
        assert_eq!(emitted,locations);
        assert_eq!(io.arguments.iter().map(|a|a.varyings[0] as u32).collect::<Vec<_>>(),locations);
        let wgsl=iridia::emit::wgsl(&p)?;
        let module=naga::front::wgsl::parse_str(&wgsl).map_err(|e|e.emit_to_string(&wgsl))?;
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(),naga::valid::Capabilities::all()).validate(&module).map_err(|e|format!("{e:?}"))?;
        fs::write(out.join(format!("{name}.wgsl")),&wgsl)?;
        fs::write(out.join(format!("{name}.interface.json")),serde_json::to_vec_pretty(&p.interface)?)?;
        if name=="unused_inputs" {
            let mut unknown=p.interface.clone();
            for v in &mut unknown.inputs { v.provenance.input_undeclared=false; }
            assert_eq!(iridia::entry_io(&unknown)?.arguments.len(),4);
            let mut contradictory=p.interface.clone();
            for v in &mut contradictory.inputs { v.used=true; }
            assert_eq!(iridia::entry_io(&contradictory)?.arguments.len(),4);
            assert_eq!(p.interface.inputs.iter().map(|v|v.provenance.input_undeclared).collect::<Vec<_>>(),vec![false,true,true,false]);
            for stage in [Stage::Pixel,Stage::Hull,Stage::Domain,Stage::Geometry] {
                let mut interface=p.interface.clone(); interface.stage=stage; interface.outputs.clear();
                assert_eq!(iridia::entry_io(&interface)?.arguments.len(),4);
            }
            let mut tess=p.interface.clone(); tess.facts=StageFacts::VertexWithoutPosition;
            assert_eq!(iridia::stage_functions(&tess)?.expect("tess vertex functions")[0].arguments.len(),4);
            let mut builtin=p.interface.inputs[0].clone(); builtin.label.name="SV_VertexID".into();
            builtin.system=Some(SystemValue::VertexIndex); builtin.used=false;
            builtin.value=Value{scalar:ScalarType::Uint,width:1}; builtin.provenance=Default::default();
            let mut interface=p.interface.clone(); interface.inputs.push(builtin);
            assert_eq!(iridia::entry_io(&interface)?.arguments.len(),3);
            interface.outputs[1].used=false;
            assert_eq!(iridia::entry_io(&interface)?.results.len(),2);
        }
        rows.push(json!({"name":name,"locations":emitted,"source_interface_preserved":true,"stock_naga_valid":true}));
    }
    fs::write(out.join("RESULT.json"),serde_json::to_vec_pretty(&json!({"rows":rows,"gpu":false,"candidate_not_admitted":true,"other_stages_builtins_outputs_tess_functions_preserved":true}))?)?;
    println!("CPU authored qualification passed"); Ok(())
}
