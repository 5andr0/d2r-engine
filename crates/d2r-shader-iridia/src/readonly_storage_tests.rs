//! Authored serialized-consistency fixtures; no source or host/GPU authority.
use super::*;
use crate::resource_contract::{BufferView, ResourceContractKind as K, RegisterClass};

fn contract(case:u32)->(K,bool,u32,serde_json::Value) {
    let typed=case==3;
    let stride=if typed{16}else if case==2{1024}else{4};
    let view=BufferView{source_first_element:0,source_num_elements:2,source_stride_bytes:stride,source_resource_bytes:stride*2};
    let resource=match case {
        0=>K::RawBuffer{view},
        1|2=>K::StructuredBuffer{stride_bytes:stride as u32,view},
        3=>K::TypedBuffer{format:"R32G32B32A32_UINT".into(),view},
        _=>unreachable!(),
    };
    let kind=match case {
        0=>iridia::BufferKind::Raw,
        1|2=>iridia::BufferKind::Structured{stride:stride as u32},
        3=>iridia::BufferKind::Typed(iridia::Value{scalar:iridia::ScalarType::Uint,width:4}),
        _=>unreachable!(),
    };
    let declaration=iridia::Resource{id:iridia::ResourceId(0),kind:iridia::ResourceKind::Buffer(kind),count:1,provenance:iridia::ResourceProvenance{name:"authored127".into(),d3d:Some(iridia::D3dBinding{class:iridia::D3dClass::ShaderResource,register:0,space:0}),..Default::default()}};
    (resource,typed,(stride*2/if typed{16}else{4}) as u32,serde_json::to_value(declaration).unwrap())
}

fn text(typed:bool,wrapped:bool,size:Option<u32>)->String {
    let item=if typed{"vec4<u32>"}else{"u32"};
    let array=match size{None=>format!("array<{item}>"),Some(n)=>format!("array<{item},{n}>")};
    let (decl,ty,read)=if wrapped{(format!("struct B{{v:{array}}}"),"B".to_string(),"b.v[0]")}else{(String::new(),array,"b[0]")};
    format!("{decl} @group(0) @binding(0) var<storage,read> b:{ty}; var<private> sink:{item}; @compute @workgroup_size(1) fn main(){{sink={read};}}")
}

fn prepared(case:u32,wrapped:bool)->(PreparedShader,bool,u32) {
    let (resource,typed,equal_count,declaration)=contract(case);
    let mut p=super::tests::prepared();
    p.caller_contract["resources"]=serde_json::json!({"revision":crate::resource_contract::RESOURCE_REVISION,"resources":[{"class":RegisterClass::ShaderResource,"register":0,"space":0,"count":1,"group":0,"binding":0,"resource":resource}]});
    p.manifest["bindings"]["resources"]=serde_json::json!([{"source_resource_id":0,"class":RegisterClass::ShaderResource,"register":0,"space":0,"group":0,"binding":0,"resource":resource,"physical_binding_required":true}]);
    let decl=serde_json::to_string(&declaration).unwrap();
    p.manifest["source_declarations"]=serde_json::json!([{"resource_id":0,"original_serialized_declaration":decl,"sha256":sha256(decl.as_bytes())}]);
    p.manifest["prepared_interface"]=serde_json::json!({"resources":[declaration]});
    let id=CacheIdentity::current(p.identity.source.clone(),&p.caller_contract,&p.linked_interface,&p.target_capabilities,&p.manifest,BTreeMap::new()).unwrap();
    let p=PreparedShader::checked(id,p.caller_contract,p.linked_interface,p.target_capabilities,p.manifest,text(typed,wrapped,None)).unwrap();
    p.validate_artifact().unwrap();
    (p,typed,equal_count)
}

#[test]
fn storage_runtime_bare_and_block_preserve_all_readonly_families() {
    for case in 0..4 {for wrapped in [false,true] {
        let (p,_,_)=prepared(case,wrapped);
        let bytes=serde_json::to_vec(&p).unwrap();
        serde_json::from_slice::<PreparedShader>(&bytes).unwrap().validate_artifact().unwrap();
    }}
}

#[test]
fn storage_fixed_bare_and_block_refuse_rehashed_prepared_artifacts() {
    let mut failures=Vec::new();
    for case in 0..4 {for wrapped in [false,true] {
        let (p,typed,equal_count)=prepared(case,wrapped);
        for count in [1,equal_count,equal_count+1] {
            let mut value=serde_json::to_value(&p).unwrap();
            value["payload"]["text"]=serde_json::Value::String(text(typed,wrapped,Some(count)));
            let mut changed:PreparedShader=serde_json::from_value(value).unwrap();
            assert!(matches!(changed.validate_artifact(),Err(Error::Identity(ref m)) if m=="prepared payload/contract checksum"));
            // Recompute both payload hashes to reach the reflected layout guard.
            changed.identity.payload_sha256=changed.payload.digest();
            changed.identity.payload_bytes_sha256=changed.payload.bytes_sha256();
            let changed:PreparedShader=serde_json::from_slice(&serde_json::to_vec(&changed).unwrap()).unwrap();
            let result=changed.validate_artifact();
            if !matches!(&result,Err(Error::Identity(m)) if m.contains("actual WGSL type/layout disagrees")) {
                failures.push(format!("case={case}, wrapped={wrapped}, fixed_count={count}, result={result:?}"));
            }
        }
    }}
    assert!(failures.is_empty(),"fixed-size reflection failures: {failures:#?}");
}
