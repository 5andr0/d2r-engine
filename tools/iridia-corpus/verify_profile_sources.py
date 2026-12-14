"""Authenticate exact profile-specific source slices, including duplicate programs."""
from pathlib import Path
import json
import struct
from run_batches import atomic, load, sha

MAIN=(lambda r: Path((r/'.git').read_text().split(':', 1)[1].strip()).parents[2] if (r/'.git').is_file() else r)(Path(__file__).resolve().parents[2])  # main checkout
B=MAIN/'artifacts/rust-migration192/iridia50/baseline54'

def stage(raw):
    assert raw[:4]==b'DXBC' and len(raw)>=32
    assert struct.unpack_from('<I',raw,24)[0]==len(raw)
    count=struct.unpack_from('<I',raw,28)[0]
    assert 32+4*count<=len(raw)
    result=[]
    for i in range(count):
        offset=struct.unpack_from('<I',raw,32+4*i)[0]
        assert offset+8<=len(raw)
        length=struct.unpack_from('<I',raw,offset+4)[0]
        assert offset+8+length<=len(raw)
        if raw[offset:offset+4]in [b'SHEX',b'SHDR']:
            assert length>=4
            value=struct.unpack_from('<I',raw,offset+8)[0]>>16
            result.append({0:'Fragment',1:'Vertex',2:'Geometry',3:'Hull',4:'Domain',5:'Compute'}[value])
    assert len(result)==1
    return result[0]

def main():
    baseline=load(B/'BASELINE_INVENTORY01.json')
    cases=baseline['current_cases']+baseline['separate_source_candidates']
    rows=[]
    for c in cases:
        s=c['source'];p=MAIN/'artifacts/rust-migration192/shader/corpus42/source'/s['path']
        raw=p.read_bytes();assert len(raw)==s['resource_bytes'] and sha(raw)==s['resource_sha256']
        assert 0<=s['offset']<=len(raw) and 0<s['byte_count']<=len(raw)-s['offset']
        dxbc=raw[s['offset']:s['offset']+s['byte_count']]
        assert sha(dxbc)==s['dxbc_sha256'] and stage(dxbc)==s['stage']
        rows.append(dict(family=c['family'],profile=s.get('identity'),source=s,full_resource_and_exact_slice_authenticated=True,
                         actual_stage=stage(dxbc)))
    result=dict(schema='iridia54-exact-profile-slices-v1',profile_source_cases=len(rows),
                current_constructor_cases=len(baseline['current_cases']),separate_candidates=len(baseline['separate_source_candidates']),
                distinct_programs=len({r['source']['dxbc_sha256']for r in rows}),rows=rows,
                reference=dict(path=str(B/'BASELINE_INVENTORY01.json'),sha256=sha((B/'BASELINE_INVENTORY01.json').read_bytes())),
                qualification='Exact profile offsets authenticated separately from the corpus canonical duplicate representative. No conversion or caller admission.',
                gpu=False,native_compiler=False)
    atomic(B/'PROFILE_SOURCE_AUTH04.json',result)
    print(json.dumps({k:result[k]for k in ['profile_source_cases','current_constructor_cases','separate_candidates','distinct_programs']}))

if __name__=='__main__':main()
