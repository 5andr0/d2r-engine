"""Authenticate every integrated adapter receipt and compare diagnostic outputs."""
import collections
import json
from pathlib import Path
from run_batches import atomic, load, sha

MAIN=(lambda r: Path((r/'.git').read_text().split(':', 1)[1].strip()).parents[2] if (r/'.git').is_file() else r)(Path(__file__).resolve().parents[2])  # main checkout
B=MAIN/'artifacts/rust-migration192/iridia50/baseline54'

def compare(folder,output):
    rows=[json.loads(s)for s in (folder/'results.jsonl').read_text().splitlines()]
    prior={r['case']['sha256']:r for r in map(json.loads,(B/'regression-sampling51-run01/results.jsonl').read_text().splitlines())}
    expected=load(MAIN/'artifacts/research/iridia-eval-20261109/cases.json')['cases']
    current={r['case']['sha256']:r for r in rows}
    assert len(current)==len(rows)==len(expected)==6938 and set(current)==set(prior)
    metadata=0; unchanged=[]; changed=[]; notes=collections.Counter(); versions=collections.Counter(); errors=[]
    for key,r in current.items():
        assert r['case']==prior[key]['case'] and r['probe_row'] is not None
        assert r['process']['exit']==0 and not r['process']['timed_out']
        for ref in r['files']:
            p=Path(ref['path']);assert p.stat().st_size==ref['bytes'] and sha(p.read_bytes())==ref['sha256']
        inventory=load(Path(r['files'][1]['path']))
        probe=r['probe_row'];assert inventory['source']==probe['source']
        assert inventory['notes']==probe['result']['notes']
        metadata+=1
        versions[(inventory['lifter'],inventory['lifter_version'],inventory['program_version'],probe['adapter_revision'])]+=1
        result=probe['result']; notes.update(result['notes'])
        if r['status']=='WGSL_CPU_VALID_DIAGNOSTIC_NOT_ADMITTED':
            assert prior[key]['status']=='WGSL_CPU_VALID'
            (unchanged if result['wgsl_sha256']==prior[key]['probe_row']['result']['wgsl_sha256'] else changed).append(key)
        else:
            assert r['status']=='CONVERSION_REFUSED' and r['case']['stage']in ['hs','ds']
            errors.append(dict(case=r['case'],error=result['error']))
    joined=[dict(profile=c['source']['identity'],stage=c['source']['stage'],sha256=c['source']['dxbc_sha256'],
                 status=current[c['source']['dxbc_sha256']]['status'])for c in load(B/'CONSTRUCTORS01.json')['registered_constructor_cases']]
    separate=[dict(family=c['family'],profile=c['source'].get('identity'),stage=c['source']['stage'],
                   sha256=c['source']['dxbc_sha256'],status=current[c['source']['dxbc_sha256']]['status'],
                   qualification='Separate original source candidate; not a registered or prepared caller')
              for c in load(B/'BASELINE_INVENTORY01.json')['separate_source_candidates']]
    resources=load(B/'BASELINE_INVENTORY01.json')['original_resource_refs']
    for ref in resources:
        p=Path(ref['path']);assert p.stat().st_size==ref['bytes'] and sha(p.read_bytes())==ref['sha256']
    result=dict(schema='iridia54-integrated-regression-v1',complete=True,expected=6938,
                status_counts=dict(collections.Counter(r['status']for r in rows)),
                source_inventories_authenticated=metadata,original_named_resources_reauthenticated=len(resources),
                sampling_output_hashes_unchanged=len(unchanged),changed_hashes=changed,
                emission_refusals=errors,current_caller_stage_cases=joined,separate_source_candidates=separate,notes=dict(notes),
                note_programs=sum(bool(r['probe_row']['result']['notes'])for r in rows),
                versions=[dict(lifter=k[0],lifter_version=k[1],program_version=k[2],adapter_revision=k[3],cases=n)for k,n in versions.items()],
                run_summary=load(folder/'SUMMARY.json'),
                evidence=[dict(path=str(p),bytes=p.stat().st_size,sha256=sha(p.read_bytes()))for p in
                          [folder/'IDENTITY.json',folder/'results.jsonl',folder/'SUMMARY.json',B/'SAMPLING_REGRESSION01.json',B/'BASELINE_INVENTORY01.json',B/'CORE_RELEASE_RUN_PLAN03.json',B/'CB_EXTENTS_SUPPLEMENT02.json']],
                qualification='Full original resource/slice authentication and diagnostic stock-Naga validation. No typed caller admission, device result or runtime cache promotion.',
                gpu=False,native_compiler=False,readiness='DIAGNOSTIC_ONLY_NOT_READY')
    assert len(unchanged)==6936 and not changed and metadata==6938
    atomic(output,result)
    print(json.dumps(dict(status_counts=result['status_counts'],unchanged=len(unchanged),metadata=metadata)))

if __name__=='__main__':
    import argparse
    a=argparse.ArgumentParser();a.add_argument('--run',type=Path,required=True);a.add_argument('--output',type=Path,required=True)
    args=a.parse_args();compare(args.run,args.output)
