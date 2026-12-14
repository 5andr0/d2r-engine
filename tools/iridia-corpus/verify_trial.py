"""Verify the retained immutable Iridia CPU trial without rerunning conversion."""
import argparse
import collections
import hashlib
import json
from pathlib import Path
import re

def sha(data): return hashlib.sha256(data).hexdigest()
def load(path): return json.loads(path.read_text(encoding='utf-8-sig'))

def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--trial',type=Path,required=True)
    ap.add_argument('--corpus',type=Path,required=True)
    ap.add_argument('--output',type=Path,required=True)
    a=ap.parse_args();a.output.mkdir(parents=True,exist_ok=True)
    summary=load(a.trial/'SUMMARY.json')
    checked={}
    for name,key in [('src/main.rs','authored_probe_sha256'),('Cargo.lock','cargo_lock_sha256'),('results.jsonl','results_sha256')]:
        raw=(a.trial/name).read_bytes();actual=sha(raw)
        if actual!=summary[key]:raise ValueError('Retained trial hash mismatch: '+name)
        checked[name]=dict(bytes=len(raw),sha256=actual)
    cases=load(a.trial/'cases.json')['cases']
    rows=[json.loads(s) for s in (a.trial/'results.jsonl').read_text(encoding='utf-8').splitlines()]
    corpus=load(a.corpus);programs={p['sha256']:p for p in corpus['programs']}
    if len(cases)!=6938 or len(rows)!=6938 or len({c['sha256']for c in cases})!=6938:
        raise ValueError('Exact distinct corpus cardinality')
    if {c['sha256']for c in cases}!=set(programs):raise ValueError('Trial/corpus program identity set mismatch')
    statuses=collections.Counter();stages={};baseline=collections.Counter();notes=collections.Counter()
    failures=[];with_notes=0;cache={};resources={};source_bytes=0
    for index,(case,row)in enumerate(zip(cases,rows)):
        if row['index']!=index or row['case']!=case:raise ValueError('Trial result index/case mismatch')
        p=programs[case['sha256']]
        if not any(o['path']==case['path']and o['resource_sha256']==case['resource_sha256']and o['offset']==case['offset']and o['bytes']==case['bytes']for o in p['occurrences']):
            raise ValueError('Trial source occurrence not in original inventory')
        path=Path(case['source'])
        if str(path)not in cache:
            raw=path.read_bytes()
            if sha(raw)!=case['resource_sha256']:raise ValueError('Original full resource hash changed')
            cache[str(path)]=raw;resources[str(path)]=dict(bytes=len(raw),sha256=sha(raw));source_bytes+=len(raw)
        raw=cache[str(path)][case['offset']:case['offset']+case['bytes']]
        if len(raw)!=case['bytes']or sha(raw)!=case['sha256']:raise ValueError('Original slice hash changed')
        result=row['result'];status=result['status'];statuses[status]+=1
        stages.setdefault(case['stage'],collections.Counter())[status]+=1
        if case['baseline']:baseline[status]+=1
        if row['gpu_equivalence']is not False:raise ValueError('Unexpected trial GPU claim')
        if status=='WGSL_CPU_VALID':
            if result.get('source_fidelity_approved')is not False:raise ValueError('Unexpected fidelity claim')
            ns=result.get('notes',[]);with_notes+=bool(ns)
            for note in set(ns):
                if note.startswith('a typed buffer view'):notes['typed_buffer_view']=notes.get('typed_buffer_view',0)+1
                elif note.startswith('a typed unordered-access view'):notes['storage_image_format']=notes.get('storage_image_format',0)+1
                elif note.startswith('the thread group'):notes['compute_device_limit']=notes.get('compute_device_limit',0)+1
                else:notes['OTHER:'+note]+=1
        else:
            failures.append(dict(index=index,case=case,status=status,error=result.get('error'),
                                 metadata_gap='Retained probe returned before retaining notes/interface/bindings for this failing case'))
    if dict(statuses)!=summary['status_counts']or {s:dict(c)for s,c in stages.items()}!=summary['stage_status_counts']:
        raise ValueError('Recomputed trial status counts disagree')
    if dict(baseline)!=summary['registered_baseline_counts']or with_notes!=summary['valid_wgsl_with_notes']:
        raise ValueError('Recomputed baseline/notes counts disagree')
    for name in ['Cargo.toml','cases.json','SUMMARY.json','dependency-audit.json']:
        raw=(a.trial/name).read_bytes();checked[name]=dict(bytes=len(raw),sha256=sha(raw))
    report=dict(schema='iridia54-trial-independent-verification-v1',status='VERIFIED_IMMUTABLE_CPU_TRIAL',
        checked_summary_hashes=checked,cases=len(cases),unique_original_containers=len(programs),
        trial_status_counts=dict(statuses),stage_status_counts={s:dict(c)for s,c in stages.items()},
        historical_registered_baseline_distinct_programs=24,historical_registered_baseline_outcomes=dict(baseline),
        successful_programs_with_notes=with_notes,successful_note_classes=dict(notes),
        original_resources_checked=len(resources),original_resource_bytes_read=source_bytes,resources=resources,
        original_slice_hashes_checked=6938,corpus_inventory_sha256=sha(a.corpus.read_bytes()),
        production_readiness='NOT_ESTABLISHED_FOR_ANY_CASE_BY_THIS_GENERIC_TRIAL',
        limitations=['CPU WGSL validity is not prepared caller/resource/linkage/device acceptance.',
                    'Failure rows do not retain Iridia module notes, resource declarations or stage interface metadata.',
                    'Trial uses lift() without evidenced per-caller lift_with constant-buffer extents.',
                    'No runtime admission, numeric/GPU/Metal parity or fallback approval is inferred.'],
        native_shader_compiler_used_by_this_verification=False,GPU=False,build=False,
        confidence='High for pinned bytes/identity/count reconstruction; actual semantics and caller preparation unproved.')
    for name,value in [('TRIAL_VERIFIED01.json',report),('TRIAL_FAILURES01.json',failures)]:
        target=a.output/name
        with target.open('x',encoding='utf-8')as f:json.dump(value,f,indent=2)
    print(json.dumps({k:v for k,v in report.items()if k not in ['resources','checked_summary_hashes']},indent=2))

if __name__=='__main__':main()
