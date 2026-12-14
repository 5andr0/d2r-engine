"""Join exact constructors to retained caller identities; no readiness inference."""
import argparse
import collections
import hashlib
import json
from pathlib import Path
import re

def load(p):return json.loads(p.read_text(encoding='utf-8-sig'))
def sha(b):return hashlib.sha256(b).hexdigest()
def main():
    ap=argparse.ArgumentParser(description=__doc__);ap.add_argument('--root',type=Path,required=True)
    ap.add_argument('--constructors',type=Path,required=True);ap.add_argument('--output',type=Path,required=True)
    a=ap.parse_args();a.output.mkdir(parents=True,exist_ok=True)
    constructors=load(a.constructors);cases=constructors['registered_constructor_cases']
    known={(x['source']['identity'],{'Vertex':'vs','Fragment':'ps','Compute':'cs'}[x['source']['stage']]):x for x in cases}
    roots=[a.root/'artifacts/rust-migration192/shader/source-attestation26/regression26-final',
           a.root/'artifacts/rust-migration192/shader/water35-mixed/probe01',
           a.root/'artifacts/rust-migration192/shader/standard-rock38-instance/probe01']
    paths=[]
    for root in roots:
        for p in root.rglob('*.json'):
            if p.name not in ('receipt.json','identity.json')and not re.fullmatch(r'[a-f0-9]{64}\.json',p.name):continue
            if any(any(t in part.lower()for t in ('negative','tamper','corrupt','mutant','rejected'))for part in p.parts):continue
            paths.append(p)
    paths.append(a.root/'artifacts/rust-migration192/render/shared-resources48/iridia-hold11/PHASE0_CONTRACT_INDEX.json')
    found={};refs={};errors=[];identities=[]
    prune={'artifact','shader','wgsl','lowering','nodes','graph','instructions','projections','module','text'}
    def walk(x,path,loc='$',parent=None):
        if isinstance(x,dict):
            if {'source_profile','source_stage','original_dxbc_sha256','compiler','options'}<=x.keys():
                key=(x['source_profile'],x['source_stage'])
                if key in known:
                    source=known[key]['source']
                    if x['original_dxbc_sha256']!=source['dxbc_sha256']or x['original_resource_sha256']!=source['resource_sha256']:
                        errors.append(dict(path=str(path),location=loc,error='Profile identity/source mismatch'));return
                    digest=sha(json.dumps(x,sort_keys=True,separators=(',',':')).encode())
                    if digest not in found:
                        row=dict(metadata_sha256=digest,profile=key[0],stage=key[1],identity=x,locations=[])
                        found[digest]=row;identities.append(row)
                    found[digest]['locations'].append(dict(path=str(path),location=loc,
                        recorded_cache_key=parent.get('cache_key')if isinstance(parent,dict)else None))
                return
            for k,v in x.items():
                if k not in prune:walk(v,path,loc+'.'+k,x)
        elif isinstance(x,list):
            for i,v in enumerate(x):walk(v,path,loc+f'[{i}]',parent)
    for p in sorted(set(paths)):
        try:
            data=p.read_bytes()
            if len(data)>20*1024*1024:raise ValueError('Metadata file exceeds20MiB inspection limit')
            j=json.loads(data);refs[str(p)]=dict(bytes=len(data),sha256=sha(data));walk(j,p)
        except (ValueError,OSError)as error:errors.append(dict(path=str(p),error=str(error)))
    bycase=collections.defaultdict(list)
    for row in identities:bycase[(row['profile'],row['stage'])].append(row['metadata_sha256'])
    matrix=[]
    for key,case in known.items():
        matrix.append(dict(case_id=key[0]+'/'+key[1],**case,legacy_cache_identity_variants=bycase[key],
                          contract_evidence='RETAINED_EXACT_IDENTITY'if bycase[key]else'MISSING_CANONICAL_IDENTITY_METADATA',
                          bound_CB_qualification='Reflected minimum and declared size are not automatically the actual bound caller extent',
                          iridia_preparation='NOT_IMPLEMENTED_OR_ACCEPTED_BY_THIS_INVENTORY'))
    report=dict(schema='iridia54-caller-contract-evidence-v1',head='69d9662d37f7758edb9a090470bf56f3f0d50b12',
        source_constructor_cases=len(cases),distinct_original_programs=24,identities=identities,cases=matrix,
        coverage=dict(cases_with_identity=sum(bool(x['legacy_cache_identity_variants'])for x in matrix),
                      cases_missing_identity=sum(not x['legacy_cache_identity_variants']for x in matrix),
                      distinct_cache_metadata=len(identities)),references=refs,errors=errors,
        scope='Retained identity/view/null/host metadata only. No new compiler or caller authority, no prepared readiness.',GPU=False)
    with(a.output/'CALLER_CONTRACTS01.json').open('x',encoding='utf-8')as f:json.dump(report,f,indent=2)
    print(json.dumps(dict(coverage=report['coverage'],errors=errors,
                         missing=[x['case_id']for x in matrix if not x['legacy_cache_identity_variants']],
                         metadata_files=len(refs)),indent=2))

if __name__=='__main__':main()
